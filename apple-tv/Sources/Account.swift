import Foundation
import PolarKit

/// The account on this Apple TV, powered directly by `PolarClient` (`crates/account` + `crates/app`
/// via `PolarKit`) with zero third-party Swift dependencies.
///
/// Handles TV code sign-in ("Sign in a TV"), profile switching, encrypted sync (including optional
/// passphrase unlock), and signing out. Sessions stay in Keychain via `KeychainSecretStore`.
@MainActor
final class Account: ObservableObject {
    enum State: Equatable {
        /// This build has no account server (`PolaritySupabaseURL` empty): Home with the index's rows.
        case unavailable
        /// Reading the kept session.
        case starting
        /// Not signed in; `problem` says why the last try didn't work.
        case signedOut(problem: String?)
        /// Asking the server for a code.
        case requesting
        /// Showing `code` until it's approved on another device or `expires`.
        case waiting(code: String, expires: Date)
        /// Signed in, with more than one profile to pick from.
        case choosing([AccountProfile])
        /// Signed in, or not signing in at all (`profile` nil): Home.
        case watching(AccountProfile?)
    }

    @Published private(set) var state: State = .starting
    /// A profile's settings the TV can't use yet (locked passphrase, no add-ons, or offline).
    @Published private(set) var notice: String?
    /// True when the active profile's synced keys/add-ons are sealed with a passphrase.
    @Published private(set) var secretsLocked = false
    @Published private(set) var syncing = false

    private let library: Library
    private var waiting: Task<Void, Never>?

    /// How often the TV asks whether its code was approved (`TV_POLL_MS` in src/lib/account/tvSignIn.ts).
    private static let poll: Duration = .seconds(3)
    private static let skippedKey = "polar.signInSkipped"

    init(library: Library) {
        self.library = library
    }

    private var client: PolarClient? { library.client }

    /// Whether a session is kept on this Apple TV.
    var signedIn: Bool {
        client?.accountStatus().signedIn ?? false
    }

    /// At launch: the kept session and profile, else the sign-in screen (unless skipped before).
    func start() async {
        guard state == .starting else { return }
        guard let client else {
            state = .unavailable
            return
        }
        let status = client.accountStatus()
        guard status.configured else {
            state = .unavailable
            return
        }
        if status.signedIn {
            await loadProfiles(pickSaved: true)
        } else if UserDefaults.standard.bool(forKey: Account.skippedKey) {
            state = .watching(nil)
        } else {
            state = .signedOut(problem: nil)
        }
    }

    /// Asks the server for a code and waits for it to be approved on another device.
    func signIn() {
        guard let client, client.accountStatus().configured else { return }
        waiting?.cancel()
        state = .requesting
        waiting = Task { await self.requestAndWait() }
    }

    /// Home without an account: the index's rows, no add-ons. Remembered until the next sign-in.
    func skip() {
        waiting?.cancel()
        UserDefaults.standard.set(true, forKey: Account.skippedKey)
        state = .watching(nil)
    }

    /// Back to the sign-in screen from Home (after skipping it).
    func showSignIn() {
        state = .signedOut(problem: nil)
    }

    /// Who's watching again, from Home.
    func switchProfile() async {
        await loadProfiles(pickSaved: false)
    }

    func choose(_ profile: AccountProfile) async {
        guard let client else { return }
        do {
            _ = try await client.accountSelectProfile(profileId: profile.id, importLocal: false)
        } catch {
            notice = "This profile couldn't be selected right now. \(Account.describe(error))"
            state = .watching(profile)
            return
        }
        state = .watching(profile)
        await syncAndApply()
    }

    /// Manually triggers a full account sync (library, watch progress, settings, add-ons).
    func syncNow() async {
        await syncAndApply()
    }

    /// Unlocks a passphrase-sealed profile directly on Apple TV, then reloads Home.
    func unlockPassphrase(_ passphrase: String) async throws {
        guard let client else {
            throw CoreError.Unsupported(message: "Core is unavailable.")
        }
        syncing = true
        defer { syncing = false }
        _ = try await client.accountUnlockPassphrase(passphrase: passphrase)
        updateNotice(from: client.accountStatus())
        await library.reloadHome()
    }

    /// Signs this Apple TV out (only this one) and forgets its profile, add-ons and keys.
    func signOut() async {
        waiting?.cancel()
        if let client {
            _ = try? await client.accountSignOut(flushFirst: true)
        }
        UserDefaults.standard.removeObject(forKey: Account.skippedKey)
        notice = nil
        secretsLocked = false
        state = .signedOut(problem: nil)
        await library.reloadHome()
    }

    // MARK: - Signing in

    private func requestAndWait() async {
        guard let client else { return }
        let started: TvCodeRequest
        do {
            // What the other device asks: "Sign in on Apple TV?". The kind of device, never a name.
            started = try await client.accountTvStart(deviceLabel: "Apple TV")
        } catch {
            if !Task.isCancelled { state = .signedOut(problem: Account.describe(error)) }
            return
        }

        let expires = Date(timeIntervalSince1970: Double(started.expiresAtMs) / 1000.0)
        state = .waiting(code: started.formattedCode, expires: expires)

        while !Task.isCancelled {
            try? await Task.sleep(for: Account.poll)
            if Task.isCancelled { return }
            // A little after the expiry: the server's clock decides, and it says "expired" itself.
            if Date() > expires.addingTimeInterval(6) {
                state = .signedOut(problem: "The code expired. Get a new one to try again.")
                return
            }
            // A failed ask (offline for a moment) is just tried again.
            guard let claim = try? await client.accountTvClaim(poll: started.poll) else { continue }
            if Task.isCancelled { return }
            switch claim {
            case .pending:
                continue
            case .approved:
                UserDefaults.standard.removeObject(forKey: Account.skippedKey)
                await loadProfiles(pickSaved: true)
                return
            case .denied:
                state = .signedOut(problem: "The sign-in was declined on the other device.")
                return
            case .expired:
                state = .signedOut(problem: "The code expired. Get a new one to try again.")
                return
            }
        }
    }

    // MARK: - Profiles and settings

    /// The account's profiles: the active one, the only one, or Who's watching.
    private func loadProfiles(pickSaved: Bool) async {
        guard let client else { return }
        let profiles: [AccountProfile]
        do {
            profiles = try await client.accountRefreshProfiles()
        } catch {
            let status = client.accountStatus()
            if !status.signedIn {
                state = .signedOut(problem: "Your sign-in on this Apple TV has ended. Sign in again.")
            } else {
                // Offline at launch: Home works with cached data, synced again next time.
                let cached = status.activeProfileId.flatMap { id in status.profiles.first { $0.id == id } }
                state = .watching(cached)
                notice = "Your account couldn't be reached right now. \(Account.describe(error))"
                await library.reloadHome()
            }
            return
        }

        let activeId = client.accountStatus().activeProfileId
        if pickSaved, let kept = profiles.first(where: { $0.id == activeId }) {
            await choose(kept)
        } else if profiles.count == 1 {
            await choose(profiles[0])
        } else if profiles.isEmpty {
            state = .watching(nil)
            notice = "This account has no profiles yet. Make one on another device, then pick it here from Account."
        } else {
            state = .choosing(profiles)
        }
    }

    private func syncAndApply() async {
        guard let client else { return }
        syncing = true
        defer { syncing = false }
        do {
            _ = try await client.accountSyncNow()
            updateNotice(from: client.accountStatus())
        } catch {
            notice = "This profile's settings couldn't be synced right now. \(Account.describe(error))"
        }
        await library.reloadHome()
    }

    private func updateNotice(from status: AccountStatusInfo) {
        let locked = status.secretsMode == .locked || status.hasUnopenedSecrets
        secretsLocked = locked
        if locked {
            notice = "This profile's add-ons and keys are sealed with a passphrase. Unlock it in Account to sync them here."
        } else if let problem = status.settingsProblem, !problem.isEmpty {
            notice = problem
        } else if (client?.addons().isEmpty ?? true) {
            notice = "This profile has no add-ons, so there are no sources to play. Add-ons are added on another device, in Settings → Add-ons."
        } else {
            notice = nil
        }
    }

    // MARK: - Words

    /// What a failed call means for the user.
    static func describe(_ error: Error) -> String {
        let raw = error.localizedDescription.trimmingCharacters(in: .whitespacesAndNewlines)
        if !raw.isEmpty {
            return raw
        }
        if error is URLError {
            return "Can't reach the server. Check the Apple TV's network connection."
        }
        return "Something went wrong. Try again."
    }
}
