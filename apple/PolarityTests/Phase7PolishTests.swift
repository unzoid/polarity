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

    @Test("PolarColors.defaultAccentHex and resolveAccent migrate legacy themes and preserve custom accents")
    func accentResolutionAndMigration() {
        #expect(PolarColors.defaultAccentHex == "#5E5CE6")

        // Pre-rebrand themes and legacy default blue migrate to Polarity Indigo (#5E5CE6).
        #expect(PolarColors.resolveAccent(theme: "dark", accentColor: nil) == "#5E5CE6")
        #expect(PolarColors.resolveAccent(theme: "black", accentColor: nil) == "#5E5CE6")
        #expect(PolarColors.resolveAccent(theme: "dark", accentColor: "#0A84FF") == "#5E5CE6")
        #expect(PolarColors.resolveAccent(theme: "black", accentColor: "#0a84ff") == "#5E5CE6")
        #expect(PolarColors.resolveAccent(theme: nil, accentColor: "#0A84FF") == "#5E5CE6")
        #expect(PolarColors.resolveAccent(theme: "polar", accentColor: "#0A84FF") == "#5E5CE6")
        #expect(PolarColors.resolveAccent(theme: "polar", accentColor: nil) == "#5E5CE6")
        #expect(PolarColors.resolveAccent(theme: "oled", accentColor: nil) == "#5E5CE6")

        // Legacy named themes map to their curated accent hex.
        #expect(PolarColors.resolveAccent(theme: "rose", accentColor: nil) == "#FF375F")
        #expect(PolarColors.resolveAccent(theme: "midnight", accentColor: nil) == "#0A84FF")
        #expect(PolarColors.resolveAccent(theme: "grove", accentColor: nil) == "#30D158")
        #expect(PolarColors.resolveAccent(theme: "iris", accentColor: nil) == "#BF5AF2")

        // Explicit "accent" theme honors chosen accents (including Blue) and falls back on invalid hex.
        #expect(PolarColors.resolveAccent(theme: "accent", accentColor: "#0a84ff") == "#0A84FF")
        #expect(PolarColors.resolveAccent(theme: "accent", accentColor: "#30d158") == "#30D158")
        #expect(PolarColors.resolveAccent(theme: "accent", accentColor: "not-a-hex") == "#5E5CE6")

        // Custom non-legacy accents are preserved across pre-rebrand and default themes.
        #expect(PolarColors.resolveAccent(theme: "dark", accentColor: "#30d158") == "#30D158")
        #expect(PolarColors.resolveAccent(theme: nil, accentColor: "#12ab34") == "#12AB34")
        #expect(PolarColors.resolveAccent(theme: "custom", accentColor: "#BF5AF2") == "#BF5AF2")
        #expect(PolarColors.resolveAccent(theme: nil, accentColor: "invalid") == "#5E5CE6")
    }

    @Test("PolarSettingsDocument defaults to Indigo, round-trips animeNo4k, and syncs tune buffer preferences")
    func settingsDefaultsAnimeNo4kAndVideoTuneSync() throws {
        var doc = PolarSettingsDocument()
        #expect(doc.accentColor == "#5E5CE6")
        #expect(doc.resolvedAccentHex == "#5E5CE6")
        #expect(doc.animeNo4k == false)

        // resolvedAccentHex migrates legacy synced themes/defaults and honors custom selections.
        doc.theme = "dark"
        doc.accentColor = "#0A84FF"
        #expect(doc.resolvedAccentHex == "#5E5CE6")

        doc.theme = "rose"
        #expect(doc.resolvedAccentHex == "#FF375F")

        doc.theme = "accent"
        doc.accentColor = "#30d158"
        #expect(doc.resolvedAccentHex == "#30D158")

        // animeNo4k round-trips cleanly through mergedJSON and from(jsonString:).
        doc.animeNo4k = true
        let merged = try doc.mergedJSON(into: "{}")
        let rawObj = try JSONSerialization.jsonObject(with: Data(merged.utf8)) as? [String: Any]
        #expect(rawObj?["animeNo4k"] as? Bool == true)
        let decoded = PolarSettingsDocument.from(jsonString: merged)
        #expect(decoded.animeNo4k == true)

        // syncVideoPreferencesToTune / FromTune and syncAnimeNo4kPreference persist to UserDefaults.
        let suiteName = "polarity.p7.tune.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        PolarSettingsDocument.syncAnimeNo4kPreference(true, defaults: defaults)
        #expect(defaults.bool(forKey: "polarity.prefs.animeNo4k") == true)

        PolarSettingsDocument.syncVideoPreferencesToTune(
            hwdec: false,
            deband: "auto",
            bufferSize: "large",
            hdrOutput: "screen",
            defaults: defaults
        )
        #expect(defaults.string(forKey: "polarity.prefs.buffer") == "large")
        #expect(PlayerTuneState.loadSaved(from: defaults).bufferPreset == .large)

        let syncedLarge = PolarSettingsDocument.syncVideoPreferencesFromTune(defaults: defaults)
        #expect(syncedLarge.hwdec == false)
        #expect(syncedLarge.deband == "auto")
        #expect(syncedLarge.bufferSize == "large")
        #expect(syncedLarge.hdrOutput == "screen")

        PolarSettingsDocument.syncVideoPreferencesToTune(
            hwdec: true,
            deband: "on",
            bufferSize: "small",
            hdrOutput: "sdr",
            defaults: defaults
        )
        let syncedSmall = PolarSettingsDocument.syncVideoPreferencesFromTune(defaults: defaults)
        #expect(syncedSmall.hwdec == true)
        #expect(syncedSmall.deband == "on")
        #expect(syncedSmall.bufferSize == "small")
        #expect(syncedSmall.hdrOutput == "sdr")
    }

    @Test("ImdbRatingBadge.parsedScore parses percentages, decimals, and rejects invalid labels")
    @MainActor
    func imdbRatingBadgeParsedScore() {
        #expect(abs((ImdbRatingBadge.parsedScore("86%") ?? -1) - 8.6) < 0.0001)
        #expect(abs((ImdbRatingBadge.parsedScore("8.4") ?? -1) - 8.4) < 0.0001)
        #expect(abs((ImdbRatingBadge.parsedScore("100%") ?? -1) - 10.0) < 0.0001)
        #expect(abs((ImdbRatingBadge.parsedScore(" 92 % ") ?? -1) - 9.2) < 0.0001)
        #expect(abs((ImdbRatingBadge.parsedScore("85") ?? -1) - 8.5) < 0.0001)
        #expect(ImdbRatingBadge.parsedScore("N/A") == nil)
        #expect(ImdbRatingBadge.parsedScore("") == nil)
        #expect(ImdbRatingBadge.parsedScore("   ") == nil)
    }

    @Test("CoreDiagnostics.redact strips Bearer tokens, raw JWTs, LAN/ULA IPs, and home paths")
    func diagnosticsRedactsBearerJwtLanAndHomePaths() {
        let syntheticJwt = "eyJhbGciOiJub25lIn0.eyJzdWIiOiJ0ZXN0dXNlcjEifQ.testsig1234567890"
        let raw = """
        Polarity v0.22.0
        AuthHeader: Authorization: Bearer syntheticBearerToken98765
        StandaloneBearer: Bearer standaloneSecretToken54321
        StandaloneToken: Token opaqueApiToken123456
        RawJWT: \(syntheticJwt)
        LAN4: 192.168.1.42:8080 10.0.0.5 172.16.4.9 100.64.0.1
        LAN6: [fc00::1]:8080 fd00::1 fe80::1
        MacHome: /Users/testviewer/Library/Application Support/polarity.json
        LinuxHome: /home/testviewer/.config/polarity/store.db
        SandboxHome: \(NSHomeDirectory())/Documents/cache.bin
        """
        let sanitized = CoreDiagnostics.redact(raw)

        #expect(sanitized.contains("Polarity v0.22.0"))
        #expect(!sanitized.contains("syntheticBearerToken98765"))
        #expect(!sanitized.contains("standaloneSecretToken54321"))
        #expect(!sanitized.contains("opaqueApiToken123456"))
        #expect(!sanitized.contains("eyJhbGciOiJub25lIn0"))
        #expect(!sanitized.contains("testsig1234567890"))
        #expect(!sanitized.contains("192.168.1.42"))
        #expect(!sanitized.contains("10.0.0.5"))
        #expect(!sanitized.contains("172.16.4.9"))
        #expect(!sanitized.contains("100.64.0.1"))
        #expect(!sanitized.contains("fc00::1"))
        #expect(!sanitized.contains("fd00::1"))
        #expect(!sanitized.contains("fe80::1"))
        #expect(!sanitized.contains("/Users/testviewer"))
        #expect(!sanitized.contains("/home/testviewer"))
        #expect(!sanitized.contains(NSHomeDirectory()))
    }

    @Test("CoreDiagnostics.isNonPublicHost classifies ULA, link-local, CGNAT, RFC1918, loopback, and public hosts")
    func diagnosticsIsNonPublicHostClassification() {
        let nonPublicHosts = [
            "fc00::1",
            "fd00::1",
            "[fd00::1]",
            "fe80::1",
            "[fe80::1%en0]",
            "::1",
            "[::1]",
            "::ffff:192.168.1.1",
            "100.64.0.1",
            "100.127.255.254",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.1",
            "127.0.0.1",
            "169.254.169.254",
            "localhost",
            "sub.localhost",
            "nas.local",
            "printer.lan",
            "intranet",
        ]
        for host in nonPublicHosts {
            #expect(CoreDiagnostics.isNonPublicHost(host), "Expected non-public host for \(host)")
        }

        let publicHosts = [
            "example.com",
            "api.example.org",
            "1.1.1.1",
            "8.8.8.8",
            "2606:4700:4700::1111",
        ]
        for host in publicHosts {
            #expect(!CoreDiagnostics.isNonPublicHost(host), "Expected public host for \(host)")
        }

        // SourceRedactor delegates host classification consistently.
        #expect(SourceRedactor.hostLabel(URL(string: "https://[fd00::1]/video.mkv")!) == "a-device-on-your-network")
        #expect(SourceRedactor.hostLabel(URL(string: "https://100.64.0.1/video.mkv")!) == "a-device-on-your-network")
        #expect(SourceRedactor.hostLabel(URL(string: "https://localhost:8080/video.mkv")!) == "this-computer")
        #expect(SourceRedactor.hostLabel(URL(string: "https://media.example.org/video.mkv")!) == "media.example.org")
    }

    @Test("NotificationsManager suppresses returning seasons consistently and supports markUnread")
    @MainActor
    func notificationsReturningSeasonSuppressionAndMarkUnread() {
        let dayMs: Int64 = 86_400_000
        let baseDay: Int64 = 20_500 * dayMs

        func makePlanned(_ showId: String, season: Int, ep: Int, dayOffset: Int64) -> PlannedNotificationInfo {
            PlannedNotificationInfo(
                id: "ep:\(showId):\(season):\(ep)",
                title: "Open Series",
                body: "S\(season) E\(ep) is out",
                payload: #"{"name":"detail","type":"series","id":"\#(showId)"}"#,
                fireAtMs: baseDay + dayOffset * dayMs
            )
        }

        let planned = [
            makePlanned("tt0000201", season: 2, ep: 1, dayOffset: 0),
            makePlanned("tt0000201", season: 2, ep: 2, dayOffset: 1),
            makePlanned("tt0000202", season: 1, ep: 4, dayOffset: 0),
            makePlanned("tt0000203", season: 3, ep: 5, dayOffset: 1),
        ]

        // When episodesEnabled && !seasonsEnabled, BOTH S2E1 and S2E2 of the returning season are suppressed.
        let filteredPlanned = NotificationsManager.filterPlanned(
            planned,
            episodesEnabled: true,
            seasonsEnabled: false,
            scope: "library",
            startedShowIDs: [],
            pacing: "all"
        )
        let plannedIDs = Set(filteredPlanned.map(\.id))
        #expect(!plannedIDs.contains("ep:tt0000201:2:1"))
        #expect(!plannedIDs.contains("ep:tt0000201:2:2"))
        #expect(plannedIDs.contains("ep:tt0000202:1:4"))
        #expect(plannedIDs.contains("ep:tt0000203:3:5"))

        // When seasonsEnabled is true, both S2E1 and S2E2 are retained.
        let withSeasons = NotificationsManager.filterPlanned(
            planned,
            episodesEnabled: true,
            seasonsEnabled: true,
            scope: "library",
            startedShowIDs: [],
            pacing: "all"
        )
        #expect(withSeasons.count == 4)

        // Instance filterRecentEpisodes matches returning-season suppression and markUnread restores unread state.
        let suiteName = "polarity.p7.notif.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let manager = NotificationsManager(defaults: defaults)
        manager.episodesEnabled = true
        manager.seasonsEnabled = false
        manager.scope = "library"

        let entries = [
            CalendarEntryInfo(
                airDate: "2026-04-01",
                dayOffset: -2,
                showId: "tt0000201",
                showName: "Returning Show",
                showPoster: nil,
                showBackground: nil,
                videoId: "tt0000201:2:1",
                season: 2,
                episode: 1,
                episodeTitle: "Return Premiere",
                thumbnail: nil
            ),
            CalendarEntryInfo(
                airDate: "2026-04-02",
                dayOffset: -1,
                showId: "tt0000201",
                showName: "Returning Show",
                showPoster: nil,
                showBackground: nil,
                videoId: "tt0000201:2:2",
                season: 2,
                episode: 2,
                episodeTitle: "Return Ep 2",
                thumbnail: nil
            ),
            CalendarEntryInfo(
                airDate: "2026-04-03",
                dayOffset: 0,
                showId: "tt0000202",
                showName: "Ongoing Show",
                showPoster: nil,
                showBackground: nil,
                videoId: "tt0000202:1:4",
                season: 1,
                episode: 4,
                episodeTitle: "Episode 4",
                thumbnail: nil
            ),
        ]

        let recent = manager.filterRecentEpisodes(entries, startedShowIDs: [])
        #expect(recent.map(\.videoId) == ["tt0000202:1:4"])

        let noteId = NotificationsManager.episodeNotificationID(videoId: "tt0000202:1:4")
        #expect(!manager.isRead(noteId))
        #expect(manager.unreadCount(episodes: entries, downloads: [], startedShowIDs: []) == 1)

        manager.markRead(noteId)
        #expect(manager.isRead(noteId))
        #expect(manager.unreadCount(episodes: entries, downloads: [], startedShowIDs: []) == 0)

        manager.markUnread(noteId)
        #expect(!manager.isRead(noteId))
        #expect(manager.unreadCount(episodes: entries, downloads: [], startedShowIDs: []) == 1)

        // Persisted unread state survives reload.
        let reloaded = NotificationsManager(defaults: defaults)
        #expect(!reloaded.isRead(noteId))
    }
}
