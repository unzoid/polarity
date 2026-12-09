import Foundation
import PolarKit
import Testing

@Suite("Phase 4 — Accounts, Multi-Profile & Encrypted Sync")
struct AccountSyncTests {
    private func makeClient() throws -> (PolarClient, URL, InMemoryKeychainStore) {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-account-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let paths = ClientPaths(
            dataDir: dir.path,
            cacheDir: dir.appendingPathComponent("cache").path,
            downloadsDir: dir.appendingPathComponent("downloads").path
        )
        let keychain = InMemoryKeychainStore()
        let client = try PolarClient(paths: paths, secrets: keychain, events: nil)
        return (client, dir, keychain)
    }

    @MainActor
    @Test("Avatar catalog and TV sign-in code formatting come from Rust")
    func avatarsAndTvCodeFormatting() {
        let avatars = avatarOptions()
        #expect(avatars.count == 22)
        #expect(avatars.contains(where: { $0.id == "aurora" && $0.group == "abstract" }))
        #expect(avatars.contains(where: { $0.id == "pip" && $0.group == "friends" }))

        // Every non-glass character avatar (People & Friends) must load its bundled artwork,
        // and legacy aliases must normalize identically to desktop/Rust.
        for opt in avatars {
            if opt.style == "glass" {
                #expect(ProfileAvatarView.bundledArtwork(for: opt.id) == nil)
            } else {
                #expect(ProfileAvatarView.bundledArtwork(for: opt.id) != nil)
            }
        }
        #expect(ProfileAvatarView.resolveAvatarID("panda") == "milo")
        #expect(ProfileAvatarView.resolveAvatarID("cat") == "pip")
        #expect(ProfileAvatarView.bundledArtwork(for: "panda") != nil)

        #expect(formatTvSignInCode(typed: "hjkmnpqr") == "HJKM-NPQR")
        #expect(isValidTvSignInCode(typed: "hjkm-npqr") == true)
        #expect(isValidTvSignInCode(typed: "HJKM-NPQ0") == false)
    }

    @Test("Account configuration validates HTTPS and localhost URLs")
    func accountConfigurationValidation() throws {
        let (client, dir, _) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        #expect(client.accountStatus().configured == false)
        #expect(client.configureAccount(url: "http://example.com", publishableKey: "TOKEN") == false)
        #expect(client.configureAccount(url: "https://account.example.com", publishableKey: "") == false)
        #expect(client.configureAccount(url: "http://127.0.0.1:54321", publishableKey: "TOKEN") == true)
        #expect(client.configureAccount(url: "https://account.example.com", publishableKey: "TOKEN") == true)
        #expect(client.accountStatus().configured == true)
    }

    @Test("TV sign-in code validator rejects ambiguous characters and malformed lengths")
    func tvSignInCodeEdgeCases() {
        #expect(isValidTvSignInCode(typed: "") == false)
        #expect(isValidTvSignInCode(typed: "HJKM") == false)
        #expect(isValidTvSignInCode(typed: "HJKM-NPQO") == false)
        #expect(isValidTvSignInCode(typed: "HJKM-NPQ1") == false)
        #expect(isValidTvSignInCode(typed: "HJKM-NPQI") == false)
        #expect(formatTvSignInCode(typed: "  hjkm npqr ") == "HJKM-NPQR")
        #expect(isValidTvSignInCode(typed: "  hjkm npqr ") == true)
    }

    @Test("Profile selection isolates active space and sign-out restores guest library & settings")
    func profileSpaceIsolationAndGuestRestore() async throws {
        let (client, dir, _) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        // Guest space has its own title & TMDB key.
        _ = try client.toggleLibrary(
            item: SavedTitle(id: "tt0000001", kind: "movie", name: "Big Buck Bunny", poster: nil, addedAt: 100)
        )
        try client.setTmdb(key: "GUEST_TOKEN", language: "en-US")
        #expect(client.inLibrary(id: "tt0000001") == true)

        // Switching into profile space isolates library and keeps guest setup available for Copy Setup.
        let selected = try await client.accountSelectProfile(profileId: "profile-a", importLocal: false)
        #expect(selected.activeSpace == "profile-a")
        #expect(client.inLibrary(id: "tt0000001") == false)

        _ = try client.toggleLibrary(
            item: SavedTitle(id: "tt0000002", kind: "movie", name: "Sintel", poster: nil, addedAt: 200)
        )
        #expect(client.inLibrary(id: "tt0000002") == true)

        let sources = client.accountSetupSources()
        #expect(sources.contains(where: { $0.spaceId == "local" && $0.keyCount == 1 }))

        // Setting a passphrase persists exclusively to Keychain, never to disk.
        try client.accountSetPassphrase(passphrase: "my secret phrase")
        #expect(client.accountStatus().secretsMode == .sealed)
        let accountDisk = (try? String(contentsOf: dir.appendingPathComponent("account.json"), encoding: .utf8)) ?? ""
        #expect(!accountDisk.contains("my secret phrase"))

        // Removing passphrase marks plain mode again.
        try client.accountRemovePassphrase()
        #expect(client.accountStatus().secretsMode == .plain)

        // Sign out drops profile space and restores guest space cleanly.
        let afterOut = try await client.accountSignOut(flushFirst: false)
        #expect(afterOut.activeSpace == "local")
        #expect(afterOut.signedIn == false)
        #expect(client.inLibrary(id: "tt0000001") == true)
        #expect(client.inLibrary(id: "tt0000002") == false)
    }

    @Test("AppModel routes polarity://tv-sign-in deep link with valid code to Settings")
    @MainActor
    func tvSignInDeepLinkRouting() throws {
        let (client, dir, _) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.tests.\(UUID().uuidString)")!)
        model.handleDeepLink(URL(string: "polarity://tv-sign-in?code=hjkmnpqr")!)

        #expect(model.pendingTvCode == "HJKM-NPQR")
        #expect(model.showingSettings == true)
    }

    @Test("Profile PIN validation enforces 4 ASCII digits and rejects unknown profiles")
    func profilePinValidation() throws {
        #expect(isValidProfilePin(pin: "0000") == true)
        #expect(isValidProfilePin(pin: "1234") == true)
        #expect(isValidProfilePin(pin: "9876") == true)
        #expect(isValidProfilePin(pin: "") == false)
        #expect(isValidProfilePin(pin: "123") == false)
        #expect(isValidProfilePin(pin: "12345") == false)
        #expect(isValidProfilePin(pin: "12ab") == false)
        #expect(isValidProfilePin(pin: "12 4") == false)

        let (client, dir, _) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }
        #expect(client.accountVerifyProfilePin(profileId: "nonexistent", pin: "1234") == false)
    }
}
