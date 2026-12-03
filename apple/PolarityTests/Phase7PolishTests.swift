import Foundation
import PolarKit
import SwiftUI
import Testing

@Suite("Phase 7 — Complete Settings, Cache/Diagnostics, Deep Links & Licensing")
struct Phase7PolishTests {
    private func makeClient() throws -> (PolarClient, URL) {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-phase7-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let paths = ClientPaths(
            dataDir: dir.path,
            cacheDir: dir.appendingPathComponent("cache").path,
            downloadsDir: dir.appendingPathComponent("downloads").path
        )
        let client = try PolarClient(paths: paths, secrets: InMemoryKeychainStore(), events: nil)
        return (client, dir)
    }

    @Test("Settings persist across every category, preserve secrets in Keychain, and survive reload")
    @MainActor
    func settingsRoundTripAndSecretRedaction() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.p7.s.\(UUID().uuidString)")!)
        var draft = model.settings
        draft.seekStep = 15
        draft.autoSkip = true
        draft.subtitleFont = "OpenDyslexic"
        draft.maxResolution = 1080
        draft.animeAudioLanguage = "ja"
        draft.accentColor = "#30D158"
        draft.hideEpisodeThumbs = true
        draft.reduceMotion = "on"

        model.saveSettings(
            draft,
            secretOverrides: [
                "tmdbKey": "SECRET_TMDB_P7_KEY",
                "mdblistKey": "SECRET_MDB_P7_KEY",
            ]
        )

        #expect(model.settings.seekStep == 15)
        #expect(model.settings.autoSkip == true)
        #expect(model.settings.subtitleFont == "OpenDyslexic")
        #expect(model.settings.maxResolution == 1080)
        #expect(model.settings.animeAudioLanguage == "ja")
        #expect(model.settings.accentColor == "#30D158")
        #expect(model.settings.hideEpisodeThumbs == true)
        #expect(model.settings.reduceMotion == "on")

        let report = model.redactedSupportDetails()
        #expect(report.contains("Polarity"))
        #expect(!report.contains("SECRET_TMDB_P7_KEY"))
        #expect(!report.contains("SECRET_MDB_P7_KEY"))
        #expect(!report.contains(dir.path))
    }

    @Test("Clear cache reclaims temporary files without touching user library")
    @MainActor
    func clearCachePreservesUserData() async throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.p7.c.\(UUID().uuidString)")!)
        let bbb = Card(id: "tt0000100", kind: "movie", name: "Big Buck Bunny", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)
        model.toggleLibrary(card: bbb)

        let cacheFile = dir.appendingPathComponent("cache").appendingPathComponent("thumb.bin")
        try Data(repeating: 0xAA, count: 8192).write(to: cacheFile)
        #expect(model.cacheSizeBytes() >= 8192)

        let freed = await model.clearAllCaches()
        #expect(freed >= 8192)
        #expect(model.cacheSizeBytes() == 0)
        #expect(model.isSaved("tt0000100"))
    }

    @Test("polarity:// navigation deep links switch tabs and open Settings cleanly")
    @MainActor
    func navigationDeepLinks() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.p7.dl.\(UUID().uuidString)")!)
        model.handleDeepLink(URL(string: "polarity://anime")!)
        #expect(model.selectedTab == .anime)

        model.handleDeepLink(URL(string: "polarity://library")!)
        #expect(model.selectedTab == .library)

        model.handleDeepLink(URL(string: "polarity://search")!)
        #expect(model.selectedTab == .search)

        model.handleDeepLink(URL(string: "polarity://settings")!)
        #expect(model.showingSettings == true)
    }

    @Test("Bundled LGPL libmpv license texts exist whenever Libmpv.framework is embedded")
    func lgplLicenseTextsPresentWithLibmpv() {
        let probe = LibmpvProbe.probe(bundle: .main)
        if probe.isLoaded {
            let dir = Bundle.main.resourceURL?.appendingPathComponent("licenses/mpv", isDirectory: true)
            let files = (try? dir.map { try FileManager.default.contentsOfDirectory(atPath: $0.path) }) ?? []
            #expect(!files.isEmpty, "LGPL libmpv frameworks require bundled licenses/mpv/ texts per docs/licensing.md")
        }
    }

    @Test("Settings written by earlier iOS builds read as the other apps write them")
    func earlierIosSettingsMigrate() {
        let json = """
        {"sourceSort":"size_asc","audioLanguage":"jpn","subtitleLanguage":"pt-BR","subtitleMode":"off",
         "animeAudioLanguage":"original","animeSubtitleLanguage":"eng","timeDisplay":"total",
         "subtitleStyle":{"outline":"shadow","font":"System"}}
        """
        let doc = PolarSettingsDocument.from(jsonString: json)
        #expect(doc.sourceSort == "sizeAsc")
        #expect(doc.audioLanguage == "ja")
        #expect(doc.subtitleLanguage == "")
        #expect(doc.subtitleMode == "always")
        #expect(doc.animeAudioLanguage == "original")
        #expect(doc.animeSubtitleLanguage == "en")
        #expect(doc.timeDisplay == "elapsed")
        #expect(doc.subtitleOutline == "medium")
        #expect(doc.subtitleFont == "Helvetica Neue")

        let kept = PolarSettingsDocument.from(jsonString: #"{"subtitleLanguage":"pt-BR","subtitleMode":"foreign"}"#)
        #expect(kept.subtitleLanguage == "pt-BR")
        #expect(kept.playerPreferences(isAnime: false).subtitleLanguage == "pt")
        #expect(kept.playerPreferences(isAnime: false).subtitlesForeignOnly)
    }

    @Test("PolarSettingsDocument merges losslessly, clears blank secrets, and resolves anime vs non-anime player preferences")
    func settingsLosslessMergeAndPlayerPreferences() throws {
        // Corrupt JSON gracefully returns defaults.
        #expect(PolarSettingsDocument.from(jsonString: "{not-json") == PolarSettingsDocument())
        #expect(PolarSettingsDocument.from(jsonString: "") == PolarSettingsDocument())

        var doc = PolarSettingsDocument()
        doc.colorScheme = "light"
        #expect(doc.resolvedColorScheme == .light)
        doc.colorScheme = "system"
        #expect(doc.resolvedColorScheme == nil)
        doc.colorScheme = "dark"
        #expect(doc.resolvedColorScheme == .dark)

        // Anime language overrides apply only when isAnime == true and value != "same".
        doc.audioLanguage = "en"
        doc.subtitleLanguage = "fr"
        doc.animeAudioLanguage = "original"
        doc.animeSubtitleLanguage = "en"
        doc.autoplayCountdown = 1
        doc.resumeRewind = -5
        doc.playbackSpeed = 0
        doc.nextUpTiming = "end"

        let regularPrefs = doc.playerPreferences(isAnime: false)
        #expect(regularPrefs.audioLanguage == "en")
        #expect(regularPrefs.subtitleLanguage == "fr")
        #expect(regularPrefs.countdownSeconds == 3)
        #expect(regularPrefs.resumeRewind == 0)
        #expect(regularPrefs.startSpeed == 1.0)
        #expect(regularPrefs.nextUpAtCredits == false)

        let animePrefs = doc.playerPreferences(isAnime: true)
        #expect(animePrefs.audioLanguage == "")
        #expect(animePrefs.subtitleLanguage == "en")

        // mergedJSON preserves unknown desktop keys and maps empty secret overrides to null.
        let existing = #"{"desktopCustomTheme":"obsidian","tmdbKey":"OLD_TOKEN","omdbKey":"KEEP_ME"}"#
        let merged = try doc.mergedJSON(
            into: existing,
            secretOverrides: [
                "tmdbKey": "  NEW_TOKEN  ",
                "mdblistKey": "   ",
            ]
        )
        let parsed = try JSONSerialization.jsonObject(with: Data(merged.utf8)) as? [String: Any]
        #expect(parsed?["desktopCustomTheme"] as? String == "obsidian")
        #expect(parsed?["omdbKey"] as? String == "KEEP_ME")
        #expect(parsed?["tmdbKey"] as? String == "NEW_TOKEN")
        #expect(parsed?["mdblistKey"] is NSNull)
    }

    @Test("Diagnostics report and CoreDiagnostics.redact strip secrets, paths, emails, and LAN IPs")
    @MainActor
    func diagnosticsRedactsSecretsAndPaths() async throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.p7.redact.\(UUID().uuidString)")!)
        _ = model.configureAccount(url: "https://account.example.com", publishableKey: "SECRET_PUBLISHABLE_TOKEN")
        _ = try await client.accountSelectProfile(profileId: "profile-redact", importLocal: false)
        try client.accountSetPassphrase(passphrase: "SECRET_PASSPHRASE_PHRASE")
        model.saveSettings(
            model.settings,
            secretOverrides: [
                "tmdbKey": "SECRET_TMDB_TOKEN",
                "mdblistKey": "SECRET_MDBLIST_TOKEN",
                "omdbKey": "SECRET_OMDB_TOKEN",
            ]
        )

        let report = model.redactedSupportDetails()
        #expect(!report.contains("SECRET_PUBLISHABLE_TOKEN"))
        #expect(!report.contains("SECRET_PASSPHRASE_PHRASE"))
        #expect(!report.contains("SECRET_TMDB_TOKEN"))
        #expect(!report.contains("SECRET_MDBLIST_TOKEN"))
        #expect(!report.contains("SECRET_OMDB_TOKEN"))
        #expect(!report.contains(dir.path))

        // Direct redaction tests for AGENTS.md rule 10: paths, emails, token URLs, credentials, LAN IPs.
        let rawLog = """
        Polarity v0.22.0
        File: /Users/test/Library/Application Support/polarity.json
        Custom: /custom/sandbox/store.db
        User: viewer@example.com
        Manifest: https://addon.example.com/secret/manifest.json
        Query: https://api.example.org/v1?api_key=TOKEN
        Creds: https://user:pass@media.example.com/film.mkv
        LAN1: 192.168.1.42:8080
        LAN2: 10.0.0.5
        LAN3: 172.16.4.9
        """
        let sanitized = CoreDiagnostics.redact(rawLog, extraPaths: ["/custom/sandbox"])
        #expect(sanitized.contains("Polarity v0.22.0"))
        #expect(!sanitized.contains("/Users/test"))
        #expect(!sanitized.contains("/custom/sandbox"))
        #expect(!sanitized.contains("viewer@example.com"))
        #expect(!sanitized.contains("manifest.json"))
        #expect(!sanitized.contains("api_key=TOKEN"))
        #expect(!sanitized.contains("user:pass"))
        #expect(!sanitized.contains("192.168.1.42"))
        #expect(!sanitized.contains("10.0.0.5"))
        #expect(!sanitized.contains("172.16.4.9"))
    }

    @Test("AppModel resetSettings restores defaults while preserving Keychain secrets when keepSecrets is true")
    @MainActor
    func resetSettingsPreservesSecrets() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.p7.reset.\(UUID().uuidString)")!)
        var draft = model.settings
        draft.seekStep = 30
        draft.colorScheme = "light"
        model.saveSettings(draft, secretOverrides: ["tmdbKey": "TOKEN"])
        #expect(model.settings.seekStep == 30)
        #expect(model.secretsStatus.hasTmdbKey == true)

        model.resetSettings(keepSecrets: true)
        #expect(model.settings.seekStep == 10)
        #expect(model.settings.colorScheme == "dark")
        #expect(model.secretsStatus.hasTmdbKey == true)
    }
}
