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
    /// True while a profile selection, switch, passphrase unlock, or sign-out is in flight.
    @Published private(set) var busy = false
    /// True when "Who's watching?" was opened via Switch Profile and Menu can return to the prior profile.
    @Published private(set) var canCancelProfileChoice = false

    private let library: Library
    private var waiting: Task<Void, Never>?
    private var operationGeneration: UInt64 = 0
    private var signingOut = false
    private var previousProfile: AccountProfile?

    /// How often the TV asks whether its code was approved (`TV_POLL_MS` in src/lib/account/tvSignIn.ts).
    private static let poll: Duration = .seconds(3)
    private static let maxTransientClaimErrors = 5
    private static let skippedKey = "polar.signInSkipped"

    init(library: Library) {
        self.library = library
    }

    private var client: PolarClient? { library.client }

    /// Whether a session is kept on this Apple TV.
    var signedIn: Bool {
        client?.accountStatus().signedIn ?? false
    }

    private func setPreviousProfile(_ profile: AccountProfile?) {
        previousProfile = profile
        canCancelProfileChoice = profile != nil
    }

    private func beginOperation() -> UInt64 {
        operationGeneration &+= 1
        waiting?.cancel()
        waiting = nil
        return operationGeneration
    }

    private func isCurrent(_ generation: UInt64) -> Bool {
        !Task.isCancelled && generation == operationGeneration
    }

    /// Refreshes `secretsLocked` from the core's latest cached account status.
    func refreshSecretsStatus() {
        guard let client else {
            secretsLocked = false
            return
        }
        refreshSecretsLocked(from: client.accountStatus())
    }

    private func refreshSecretsLocked(from status: AccountStatusInfo) {
        secretsLocked = status.signedIn && (status.secretsMode == .locked || status.hasUnopenedSecrets)
    }

    /// At launch: the kept session and profile, else the sign-in screen (unless skipped before).
    func start() async {
        guard state == .starting else { return }
        guard let client else {
            secretsLocked = false
            state = .unavailable
            return
        }
        let status = client.accountStatus()
        guard status.configured else {
            secretsLocked = false
            state = .unavailable
            return
        }
        let generation = beginOperation()
        if status.signedIn {
            refreshSecretsLocked(from: status)
            busy = true
            defer { if generation == operationGeneration { busy = false } }
            await loadProfiles(pickSaved: true, generation: generation)
        } else if UserDefaults.standard.bool(forKey: Account.skippedKey) {
            secretsLocked = false
            state = .watching(nil)
        } else {
            secretsLocked = false
            state = .signedOut(problem: nil)
        }
    }

    /// Asks the server for a code and waits for it to be approved on another device.
    func signIn() {
        guard let client, client.accountStatus().configured else { return }
        let generation = beginOperation()
        busy = false
        syncing = false
        signingOut = false
        secretsLocked = false
        setPreviousProfile(nil)
        notice = nil
        state = .requesting
        waiting = Task { await self.requestAndWait(generation: generation) }
    }

    /// Home without an account: the index's rows, no add-ons. Remembered until the next sign-in.
    func skip() {
        _ = beginOperation()
        busy = false
        syncing = false
        signingOut = false
        secretsLocked = false
        setPreviousProfile(nil)
        UserDefaults.standard.set(true, forKey: Account.skippedKey)
        state = .watching(nil)
    }

    /// Back to the sign-in screen from Home (after skipping it).
    func showSignIn() {
        _ = beginOperation()
        busy = false
        syncing = false
        signingOut = false
        secretsLocked = false
        setPreviousProfile(nil)
        state = .signedOut(problem: nil)
    }

    /// Who's watching again, from Home.
    func switchProfile() async {
        guard !busy else { return }
        let remembered: AccountProfile?
        if case let .watching(profile?) = state {
            remembered = profile
        } else {
            remembered = nil
        }
        let generation = beginOperation()
        setPreviousProfile(remembered)
        busy = true
        defer { if generation == operationGeneration { busy = false } }
        await loadProfiles(pickSaved: false, generation: generation)
    }

    /// Returns from "Who's watching?" to the previous active profile when opened via Switch Profile.
    func cancelProfileChoice() {
        guard !busy, let previous = previousProfile else { return }
        setPreviousProfile(nil)
        notice = nil
        refreshSecretsStatus()
        state = .watching(previous)
    }

    /// Verifies a 4-digit PIN for `profileId` off the main thread.
    func verifyProfilePin(profileId: String, pin: String) async -> Bool {
        guard let client else { return false }
        return await client.accountVerifyProfilePinAsync(profileId: profileId, pin: pin)
    }

    func choose(_ profile: AccountProfile, pin: String? = nil) async {
        guard !busy, let client else { return }
        let generation = beginOperation()
        busy = true
        defer { if generation == operationGeneration { busy = false } }
        if profile.hasPin {
            guard let pin, await client.accountVerifyProfilePinAsync(profileId: profile.id, pin: pin) else {
                guard isCurrent(generation) else { return }
                notice = PolarL10n.string("apple_player.tvIncorrectPinTryAgain", defaultValue: "Incorrect PIN. Try again.")
                return
            }
            guard isCurrent(generation) else { return }
        }
        await selectProfile(profile, generation: generation)
    }

    /// Manually triggers a full account sync (library, watch progress, settings, add-ons).
    func syncNow() async {
        guard !syncing, !busy else { return }
        let generation = operationGeneration
        await syncAndApply(generation: generation)
    }

    /// Unlocks a passphrase-sealed profile directly on Apple TV, then reloads Home.
    func unlockPassphrase(_ passphrase: String) async throws {
        guard let client else {
            throw CoreError.Unsupported(
                message: PolarL10n.string("apple_player.coreUnavailable", defaultValue: "Core is unavailable.")
            )
        }
        guard !busy, !syncing else { return }
        let generation = operationGeneration
        busy = true
        syncing = true
        defer {
            if generation == operationGeneration {
                busy = false
                syncing = false
            }
        }
        _ = try await client.accountUnlockPassphrase(passphrase: passphrase)
        guard isCurrent(generation) else { return }
        updateNotice(from: client.accountStatus())
        await library.reloadHome()
    }

    /// Signs this Apple TV out (only this one) and forgets its profile, add-ons and keys.
    func signOut() async {
        guard !signingOut else { return }
        let generation = beginOperation()
        signingOut = true
        busy = true
        syncing = false
        defer {
            if generation == operationGeneration {
                signingOut = false
                busy = false
            }
        }
        if let client {
            _ = try? await client.accountSignOut(flushFirst: true)
        }
        guard isCurrent(generation) else { return }
        UserDefaults.standard.removeObject(forKey: Account.skippedKey)
        setPreviousProfile(nil)
        notice = nil
        secretsLocked = false
        state = .signedOut(problem: nil)
        await library.reloadHome()
    }

    // MARK: - Signing in

    private func requestAndWait(generation: UInt64) async {
        guard let client else { return }
        let started: TvCodeRequest
        do {
            // What the other device asks: "Sign in on Apple TV?". The kind of device, never a name.
            started = try await client.accountTvStart(deviceLabel: "Apple TV")
        } catch {
            if isCurrent(generation) { state = .signedOut(problem: Account.describe(error)) }
            return
        }
        guard isCurrent(generation) else { return }

        let expires = Date(timeIntervalSince1970: Double(started.expiresAtMs) / 1000.0)
        state = .waiting(code: started.formattedCode, expires: expires)

        var consecutiveErrors = 0
        while isCurrent(generation) {
            try? await Task.sleep(for: Account.poll)
            guard isCurrent(generation) else { return }
            // A little after the expiry: the server's clock decides, and it says "expired" itself.
            if Date() > expires.addingTimeInterval(6) {
                state = .signedOut(
                    problem: PolarL10n.string("apple_player.tvCodeExpired", defaultValue: "The code expired. Get a new one to try again.")
                )
                return
            }
            let claim: TvClaimStatus
            do {
                claim = try await client.accountTvClaim(poll: started.poll)
                consecutiveErrors = 0
            } catch {
                guard isCurrent(generation) else { return }
                if client.accountStatus().signedIn {
                    UserDefaults.standard.removeObject(forKey: Account.skippedKey)
                    await loadProfiles(pickSaved: false, generation: generation)
                    return
                }
                if Account.isTransientClaimError(error) {
                    consecutiveErrors += 1
                    if consecutiveErrors <= Account.maxTransientClaimErrors {
                        continue
                    }
                }
                state = .signedOut(problem: Account.describe(error))
                return
            }
            guard isCurrent(generation) else { return }
            switch claim {
            case .pending:
                continue
            case .approved:
                UserDefaults.standard.removeObject(forKey: Account.skippedKey)
                await loadProfiles(pickSaved: false, generation: generation)
                return
            case .denied:
                state = .signedOut(
                    problem: PolarL10n.string("apple_player.tvSignInDeclined", defaultValue: "The sign-in was declined on the other device.")
                )
                return
            case .expired:
                state = .signedOut(
                    problem: PolarL10n.string("apple_player.tvCodeExpired", defaultValue: "The code expired. Get a new one to try again.")
                )
                return
            }
        }
    }

    private static func isTransientClaimError(_ error: Error) -> Bool {
        if error is URLError { return true }
        if case CoreError.Network(message: _) = error { return true }
        return false
    }

    // MARK: - Profiles and settings

    /// The account's profiles: the active one, the only one, or Who's watching.
    private func loadProfiles(pickSaved: Bool, generation: UInt64) async {
        guard let client else { return }
        let profiles: [AccountProfile]
        do {
            profiles = try await client.accountRefreshProfiles()
        } catch {
            guard isCurrent(generation) else { return }
            let status = client.accountStatus()
            if !status.signedIn {
                secretsLocked = false
                setPreviousProfile(nil)
                state = .signedOut(
                    problem: PolarL10n.string("apple_player.tvSessionEnded", defaultValue: "Your sign-in on this Apple TV has ended. Sign in again.")
                )
            } else {
                // Offline at launch or switch: Home works with cached data, synced again next time.
                refreshSecretsLocked(from: status)
                let cached = previousProfile ?? status.activeProfileId.flatMap { id in status.profiles.first { $0.id == id } }
                setPreviousProfile(nil)
                state = .watching(cached)
                notice = PolarL10n.format(
                    "apple_player.tvAccountUnreachable",
                    defaultValue: "Your account couldn't be reached right now. %1$@",
                    Account.describe(error)
                )
                await library.reloadHome()
            }
            return
        }
        guard isCurrent(generation) else { return }

        let activeId = client.accountStatus().activeProfileId
        if pickSaved, let kept = profiles.first(where: { $0.id == activeId }) {
            await selectProfile(kept, generation: generation)
        } else if profiles.count == 1, !profiles[0].hasPin {
            await selectProfile(profiles[0], generation: generation)
        } else if profiles.isEmpty {
            secretsLocked = false
            setPreviousProfile(nil)
            state = .watching(nil)
            notice = PolarL10n.string(
                "apple_player.tvNoProfilesNotice",
                defaultValue: "This account has no profiles yet. Make one on another device, then pick it here from Account."
            )
        } else {
            secretsLocked = false
            notice = nil
            state = .choosing(profiles)
        }
    }

    private func selectProfile(_ profile: AccountProfile, generation: UInt64) async {
        guard let client else { return }
        let selectedStatus: AccountStatusInfo
        do {
            selectedStatus = try await client.accountSelectProfile(profileId: profile.id, importLocal: false)
        } catch {
            guard isCurrent(generation) else { return }
            notice = PolarL10n.format(
                "apple_player.tvProfileSelectFailed",
                defaultValue: "This profile couldn't be selected right now. %1$@",
                Account.describe(error)
            )
            let status = client.accountStatus()
            refreshSecretsLocked(from: status)
            if case .choosing = state {
                return
            }
            if !status.signedIn {
                secretsLocked = false
                setPreviousProfile(nil)
                state = .signedOut(
                    problem: PolarL10n.string("apple_player.tvSessionEnded", defaultValue: "Your sign-in on this Apple TV has ended. Sign in again.")
                )
            } else if let activeId = status.activeProfileId,
                      let actual = status.profiles.first(where: { $0.id == activeId }) {
                setPreviousProfile(nil)
                state = .watching(actual)
            } else if !status.profiles.isEmpty {
                secretsLocked = false
                state = .choosing(status.profiles)
            } else {
                secretsLocked = false
                setPreviousProfile(nil)
                state = .watching(nil)
            }
            return
        }
        guard isCurrent(generation) else { return }
        refreshSecretsLocked(from: selectedStatus)
        setPreviousProfile(nil)
        notice = nil
        state = .watching(profile)
        library.refreshSettings()
        await syncAndApply(generation: generation)
    }

    private func syncAndApply(generation: UInt64) async {
        guard let client else { return }
        syncing = true
        defer { if generation == operationGeneration { syncing = false } }
        do {
            _ = try await client.accountSyncNow()
            guard isCurrent(generation) else { return }
            updateNotice(from: client.accountStatus())
        } catch {
            guard isCurrent(generation) else { return }
            refreshSecretsLocked(from: client.accountStatus())
            notice = PolarL10n.format(
                "apple_player.tvSyncFailed",
                defaultValue: "This profile's settings couldn't be synced right now. %1$@",
                Account.describe(error)
            )
        }
        guard isCurrent(generation) else { return }
        await library.reloadHome()
    }

    private func updateNotice(from status: AccountStatusInfo) {
        let locked = status.signedIn && (status.secretsMode == .locked || status.hasUnopenedSecrets)
        secretsLocked = locked
        if locked {
            notice = PolarL10n.string(
                "apple_player.tvSecretsLockedNotice",
                defaultValue: "This profile's add-ons and keys are sealed with a passphrase. Unlock it in Account to sync them here."
            )
        } else if let problem = status.settingsProblem, !problem.isEmpty {
            notice = problem
        } else if (client?.addons().isEmpty ?? true) {
            notice = PolarL10n.string(
                "apple_player.tvNoAddonsNotice",
                defaultValue: "This profile has no add-ons, so there are no sources to play. Add-ons are added on another device, in Settings → Add-ons."
            )
        } else {
            notice = nil
        }
    }

    // MARK: - Words

    /// What a failed call means for the user.
    static func describe(_ error: Error) -> String {
        if error is URLError {
            return PolarL10n.string(
                "apple_player.tvServerUnreachable",
                defaultValue: "Can't reach the server. Check the Apple TV's network connection."
            )
        }
        let raw = error.localizedDescription.trimmingCharacters(in: .whitespacesAndNewlines)
        if !raw.isEmpty {
            return raw
        }
        return PolarL10n.string("apple_player.tvGenericTryAgain", defaultValue: "Something went wrong. Try again.")
    }
}
