import Foundation
import Observation
import os
import PolarKit
import SwiftUI
import Testing
import UIKit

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

private final class FakePlayerClockClient: PolarClient, @unchecked Sendable {
    private let localMediaURL: String
    private let segments: SkipSegments

    init(localMediaURL: String, segments: SkipSegments) {
        self.localMediaURL = localMediaURL
        self.segments = segments
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) {
        self.localMediaURL = ""
        self.segments = SkipSegments(intro: nil, recap: nil, outro: nil, postCredits: nil)
        super.init(unsafeFromHandle: handle)
    }

    override func probeStream(
        url: String,
        headers: [Header],
        probeId: UInt32?,
        isUserLink: Bool
    ) async throws -> String {
        localMediaURL
    }

    override func skipSegments(videoId: String) async throws -> SkipSegments {
        segments
    }

    override func subtitles(kind: String, videoId: String) async -> [SubtitleTrack] {
        []
    }

    override func seekPreviews(videoId: String, durationMs: UInt64) async throws -> SeekPreviewTrack? {
        nil
    }

    override func saveProgress(resume: Resume) throws {}
}

@Suite("120Hz Optimization & Interruptibility")
struct PerformanceAndInterruptibilityTests {
    private func makeClient() throws -> (PolarClient, URL) {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-120hz-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let paths = ClientPaths(
            dataDir: dir.path,
            cacheDir: dir.appendingPathComponent("cache").path,
            downloadsDir: dir.appendingPathComponent("downloads").path
        )
        let client = try PolarClient(paths: paths, secrets: InMemoryKeychainStore(), events: nil)
        return (client, dir)
    }

    private func rgba(_ color: Color) -> (r: Double, g: Double, b: Double, a: Double) {
        var r: CGFloat = -1
        var g: CGFloat = -1
        var b: CGFloat = -1
        var a: CGFloat = -1
        let resolved = UIColor(color).getRed(&r, green: &g, blue: &b, alpha: &a)
        #expect(resolved)
        return (Double(r), Double(g), Double(b), Double(a))
    }

    private func expectRGBA(
        _ color: Color,
        r expectedR: Double,
        g expectedG: Double,
        b expectedB: Double,
        a expectedA: Double,
        tolerance: Double = 0.002
    ) {
        let actual = rgba(color)
        #expect(abs(actual.r - expectedR) < tolerance)
        #expect(abs(actual.g - expectedG) < tolerance)
        #expect(abs(actual.b - expectedB) < tolerance)
        #expect(abs(actual.a - expectedA) < tolerance)
    }

    private func makeSilentWavFile(durationSeconds: Int) throws -> URL {
        let sampleRate: UInt32 = 8_000
        let channels: UInt16 = 1
        let bitsPerSample: UInt16 = 16
        let byteRate: UInt32 = sampleRate * UInt32(channels) * UInt32(bitsPerSample / 8)
        let blockAlign: UInt16 = channels * (bitsPerSample / 8)
        let dataSize: UInt32 = byteRate * UInt32(max(1, durationSeconds))
        let riffChunkSize: UInt32 = 36 + dataSize

        var data = Data(capacity: Int(44 + dataSize))
        func appendLE<T: FixedWidthInteger>(_ value: T) {
            var le = value.littleEndian
            withUnsafeBytes(of: &le) { data.append(contentsOf: $0) }
        }

        data.append(contentsOf: [0x52, 0x49, 0x46, 0x46]) // "RIFF"
        appendLE(riffChunkSize)
        data.append(contentsOf: [0x57, 0x41, 0x56, 0x45]) // "WAVE"
        data.append(contentsOf: [0x66, 0x6D, 0x74, 0x20]) // "fmt "
        appendLE(UInt32(16))
        appendLE(UInt16(1))
        appendLE(channels)
        appendLE(sampleRate)
        appendLE(byteRate)
        appendLE(blockAlign)
        appendLE(bitsPerSample)
        data.append(contentsOf: [0x64, 0x61, 0x74, 0x61]) // "data"
        appendLE(dataSize)
        data.append(Data(count: Int(dataSize)))

        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-clock-test-\(UUID().uuidString).wav")
        try data.write(to: url)
        return url
    }

    @Test("Color(polarHex:) fast parser handles 3/6/8-digit hex, prefix, casing, whitespace, and invalid inputs")
    func colorPolarHexFastParser() {
        // 3-digit RGB with/without #, uppercase/lowercase, and surrounding whitespace.
        for raw in ["#F0A", "F0A", "#f0a", "f0a", "  #f0A \t\n "] {
            expectRGBA(
                Color(polarHex: raw),
                r: 1.0,
                g: 0.0,
                b: 170.0 / 255.0,
                a: 1.0
            )
        }
        expectRGBA(Color(polarHex: "#fff"), r: 1.0, g: 1.0, b: 1.0, a: 1.0)
        expectRGBA(Color(polarHex: "000"), r: 0.0, g: 0.0, b: 0.0, a: 1.0)

        // 6-digit RRGGBB with/without #, uppercase/lowercase, and surrounding whitespace.
        for raw in ["#5E5CE6", "5E5CE6", "#5e5ce6", " \r\n 5e5CE6 \t "] {
            expectRGBA(
                Color(polarHex: raw),
                r: Double(0x5E) / 255.0,
                g: Double(0x5C) / 255.0,
                b: Double(0xE6) / 255.0,
                a: 1.0
            )
        }
        expectRGBA(
            Color(polarHex: "30d158"),
            r: Double(0x30) / 255.0,
            g: Double(0xD1) / 255.0,
            b: Double(0x58) / 255.0,
            a: 1.0
        )

        // 8-digit RRGGBBAA with/without #, uppercase/lowercase, and surrounding whitespace.
        for raw in ["#11223380", "11223380", "#11223380 ", " \t 11223380 \n"] {
            expectRGBA(
                Color(polarHex: raw),
                r: Double(0x11) / 255.0,
                g: Double(0x22) / 255.0,
                b: Double(0x33) / 255.0,
                a: Double(0x80) / 255.0
            )
        }
        expectRGBA(
            Color(polarHex: "#ff008800"),
            r: 1.0,
            g: 0.0,
            b: Double(0x88) / 255.0,
            a: 0.0
        )
        expectRGBA(
            Color(polarHex: "12ab34ff"),
            r: Double(0x12) / 255.0,
            g: Double(0xAB) / 255.0,
            b: Double(0x34) / 255.0,
            a: 1.0
        )

        // Invalid inputs fall back safely to opaque black without trapping.
        for invalid in ["", "   ", "#", "###", "not-a-hex", "#ZZZZZZ", "G12345"] {
            expectRGBA(Color(polarHex: invalid), r: 0.0, g: 0.0, b: 0.0, a: 1.0)
        }

        // Over-length hex strings stop shifting at 16 nibbles without overflowing UInt64.
        expectRGBA(
            Color(polarHex: "#00112233445566778899AABBCCDD"),
            r: Double(0x55) / 255.0,
            g: Double(0x66) / 255.0,
            b: Double(0x77) / 255.0,
            a: 1.0
        )
    }

    @Test("ImagePipeline canonical bucketing, full-res prefetch/cache lookup, and off-main blur cache")
    func imagePipelineCanonicalBucketingAndCacheBehavior() async {
        // Canonical pixel tiers and boundary rounding.
        #expect(ImagePipeline.canonicalSizes == [320, 480, 640, 960, 1200, 1600])
        let expectedBuckets: [(Int, Int)] = [
            (-10, 320),
            (0, 320),
            (64, 320),
            (320, 320),
            (321, 480),
            (400, 480),
            (480, 480),
            (481, 640),
            (520, 640),
            (600, 640),
            (640, 640),
            (641, 960),
            (800, 960),
            (960, 960),
            (961, 1200),
            (1080, 1200),
            (1200, 1200),
            (1201, 1600),
            (1600, 1600),
            (4096, 1600),
        ]
        for (requested, expected) in expectedBuckets {
            #expect(ImagePipeline.canonicalPixelSize(requested) == expected)
        }
        for tier in ImagePipeline.canonicalSizes {
            #expect(ImagePipeline.canonicalPixelSize(tier) == tier)
        }
        #expect([64, 128, 192].contains(ImagePipeline.recommendedMemoryCapacityMB))

        // Isolated pipeline instance verifies cache misses, non-HTTP rejection, cancellation,
        // full-resolution prefetch/lookup APIs, and off-main blur caching cleanly offline.
        let pipeline = ImagePipeline(memoryCapacityMB: 16, diskCapacityMB: 16)
        let posterURL = "https://media.example.com/poster-\(UUID().uuidString).jpg"
        let spriteURL = "https://media.example.com/sprite-\(UUID().uuidString).jpg"

        #expect(pipeline.cachedImageNow(for: posterURL) == nil)
        #expect(pipeline.cachedFullResolutionImageNow(for: spriteURL) == nil)
        #expect(await pipeline.cachedImage(for: posterURL, maxPixelSize: 480) == nil)
        #expect(!pipeline.isKnownMissing(posterURL))

        // Non-HTTP(S) schemes return nil immediately without marking URLs as permanently missing.
        let invalidFileURL = "file:///nonexistent/polar-test-poster.png"
        #expect(await pipeline.load(urlString: invalidFileURL, maxPixelSize: 480) == nil)
        #expect(await pipeline.load(urlString: invalidFileURL, maxPixelSize: CGFloat?(nil)) == nil)
        #expect(await pipeline.loadFullResolution(urlString: "ftp://media.example.com/sprite.jpg") == nil)
        #expect(!pipeline.isKnownMissing(invalidFileURL))

        // Prefetch APIs (downsampled and full-resolution) safely ignore blank/duplicate/non-HTTP URLs.
        await pipeline.prefetch(urls: ["", invalidFileURL, invalidFileURL], maxPixelSize: 520)
        await pipeline.prefetchFullResolution(urls: ["", invalidFileURL, invalidFileURL])
        #expect(pipeline.cachedImageNow(for: invalidFileURL) == nil)
        #expect(pipeline.cachedFullResolutionImageNow(for: invalidFileURL) == nil)
        #expect(!pipeline.isKnownMissing(invalidFileURL))

        // Cancelled tasks short-circuit both canonical and full-resolution loads with zero network I/O.
        let cancelledResult = await Task { () -> (UIImage?, UIImage?) in
            withUnsafeCurrentTask { $0?.cancel() }
            let downsampled = await pipeline.load(urlString: posterURL, maxPixelSize: 520)
            let fullRes = await pipeline.loadFullResolution(urlString: spriteURL)
            return (downsampled, fullRes)
        }.value
        #expect(cancelledResult.0 == nil)
        #expect(cancelledResult.1 == nil)
        #expect(pipeline.cachedImageNow(for: posterURL) == nil)
        #expect(pipeline.cachedFullResolutionImageNow(for: spriteURL) == nil)

        // Off-main spoiler blur caches per (key, radius) and evicts cleanly on clearAllCaches().
        let sampleImage = UIGraphicsImageRenderer(size: CGSize(width: 240, height: 120)).image { ctx in
            UIColor.systemIndigo.setFill()
            ctx.fill(CGRect(x: 0, y: 0, width: 240, height: 120))
        }
        let blurKey = "https://media.example.com/still-\(UUID().uuidString).jpg"
        #expect(pipeline.cachedBlurredImageNow(key: blurKey, radius: 14) == nil)

        let blurred = await pipeline.blurredImage(for: sampleImage, key: blurKey, radius: 14)
        #expect(blurred != nil)
        #expect(pipeline.cachedBlurredImageNow(key: blurKey, radius: 14) === blurred)
        #expect(pipeline.cachedBlurredImageNow(key: blurKey, radius: 22) == nil)
        let blurredAgain = await pipeline.blurredImage(for: sampleImage, key: blurKey, radius: 14)
        #expect(blurredAgain === blurred)

        await pipeline.clearAllCaches()
        #expect(pipeline.cachedBlurredImageNow(key: blurKey, radius: 14) == nil)
    }

    @Test("TitleDrawerCoordinator handles same-card resume, card switch, push cancel-close, and tab-switch detach")
    @MainActor
    func titleDrawerCoordinatorInterruptibility() {
        let drawer = TitleDrawerCoordinator()
        let cardA = Card(id: "tt0000401", kind: "movie", name: "Big Buck Bunny", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)
        let cardB = Card(id: "tt0000402", kind: "movie", name: "Sintel", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)
        let cardC = Card(id: "tt0000403", kind: "movie", name: "Tears of Steel", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)

        let boxA = ScreenFrameBox()
        boxA.hidden = true
        let originA = TitleDrawerOrigin(frame: CGRect(x: 16, y: 80, width: 110, height: 165), imageURL: nil, box: boxA)

        // 1. Fresh open -> begin close -> re-tap SAME card mid-close preserves entry UUID and sets .resumeFromClose.
        drawer.open(card: cardA, origin: originA)
        #expect(drawer.isPresented)
        #expect(drawer.lastOpenKind == .fresh)
        #expect(drawer.openCount == 1)
        let entryAID = drawer.topEntry?.id
        #expect(entryAID != nil)

        drawer.requestClose()
        #expect(drawer.isClosing)
        #expect(drawer.closingToken == 1)

        // pop() and duplicate requestClose() are ignored while already closing.
        drawer.requestClose()
        #expect(drawer.closingToken == 1)
        drawer.pop()
        #expect(drawer.isClosing)
        #expect(drawer.stack.count == 1)

        let originAReTap = TitleDrawerOrigin(frame: CGRect(x: 16, y: 80, width: 110, height: 165), imageURL: nil, box: boxA)
        drawer.open(card: cardA, origin: originAReTap)
        #expect(drawer.lastOpenKind == .resumeFromClose)
        #expect(!drawer.isClosing)
        #expect(!drawer.isOriginDetached)
        #expect(drawer.stack.count == 1)
        #expect(drawer.topEntry?.id == entryAID)
        #expect(drawer.openCount == 2)
        #expect(boxA.hidden == true)

        // 2. Opening a DIFFERENT card mid-close replaces stack, restores previous box.hidden = false, and sets .fresh.
        drawer.requestClose()
        #expect(drawer.isClosing)
        #expect(drawer.closingToken == 2)

        let boxB = ScreenFrameBox()
        boxB.hidden = true
        let originB = TitleDrawerOrigin(frame: CGRect(x: 140, y: 80, width: 110, height: 165), imageURL: nil, box: boxB)
        drawer.open(card: cardB, origin: originB)
        #expect(drawer.lastOpenKind == .fresh)
        #expect(!drawer.isClosing)
        #expect(!drawer.isOriginDetached)
        #expect(boxA.hidden == false)
        #expect(boxB.hidden == true)
        #expect(drawer.stack.count == 1)
        #expect(drawer.topEntry?.card.id == cardB.id)
        #expect(drawer.topEntry?.id != entryAID)
        #expect(drawer.origin?.box === boxB)
        #expect(drawer.openCount == 3)
        let entryBID = drawer.topEntry?.id

        // 3. push(...) during isClosing cancels the close and preserves the existing base entry cleanly.
        let cancelBefore = drawer.cancelCloseToken
        drawer.requestClose()
        #expect(drawer.isClosing)

        drawer.push(card: cardC)
        #expect(!drawer.isClosing)
        #expect(!drawer.isOriginDetached)
        #expect(boxB.hidden == false)
        #expect(drawer.cancelCloseToken == cancelBefore + 1)
        #expect(drawer.stack.count == 2)
        #expect(drawer.stack[0].id == entryBID)
        #expect(drawer.stack[1].card.id == cardC.id)
        #expect(drawer.canGoBack)

        // 4. detachOriginForTabSwitch() restores box.hidden = false and marks origin detached without wiping an in-flight close.
        boxA.hidden = true
        drawer.open(card: cardA, origin: originA)
        let freshAID = drawer.topEntry?.id
        drawer.requestClose()
        #expect(drawer.isClosing)
        let detachBefore = drawer.originDetachToken

        drawer.detachOriginForTabSwitch()
        #expect(boxA.hidden == false)
        #expect(drawer.isOriginDetached)
        #expect(drawer.originDetachToken == detachBefore + 1)
        #expect(drawer.isClosing)
        #expect(drawer.isPresented)
        #expect(drawer.stack.count == 1)
        #expect(drawer.topEntry?.id == freshAID)

        // Repeated detach calls during the same close are idempotent.
        drawer.detachOriginForTabSwitch()
        #expect(drawer.originDetachToken == detachBefore + 1)

        drawer.finishClose()
        #expect(!drawer.isPresented)
        #expect(!drawer.isClosing)
        #expect(!drawer.isOriginDetached)
        #expect(drawer.origin == nil)
        #expect(drawer.lastOpenKind == .fresh)
    }

    @Test("AppModel O(1) meta ID caches, monotonic revisions, and appearancePreferences isolation")
    @MainActor
    func appModelCachesRevisionsAndAppearanceIsolation() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let suiteName = "polarity.120hz.model.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let model = AppModel(client: client, defaults: defaults)
        let movieA = Card(id: "tt0000501", kind: "movie", name: "Big Buck Bunny", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)
        let movieB = Card(id: "tt0000502", kind: "movie", name: "Sintel", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)

        // No-op reload preserves all monotonic revision counters.
        let libRev0 = model.libraryRevision
        let cwRev0 = model.continueWatchingRevision
        let histRev0 = model.watchHistoryRevision
        let dlRev0 = model.downloadsRevision
        let plRev0 = model.playlistsRevision

        model.reloadLocalState()
        #expect(model.libraryRevision == libRev0)
        #expect(model.continueWatchingRevision == cwRev0)
        #expect(model.watchHistoryRevision == histRev0)
        #expect(model.downloadsRevision == dlRev0)
        #expect(model.playlistsRevision == plRev0)

        // Library toggle bumps libraryRevision without disturbing unrelated slices.
        model.toggleLibrary(card: movieA)
        #expect(model.libraryRevision > libRev0)
        #expect(model.isSaved(movieA.id))
        #expect(model.playlistsRevision == plRev0)
        #expect(model.downloadsRevision == dlRev0)

        let libRev1 = model.libraryRevision
        model.toggleLibrary(card: movieA)
        #expect(model.libraryRevision > libRev1)
        #expect(!model.isSaved(movieA.id))

        // Progress mutations update continueWatchingMetaIDs, watchHistoryMetaIDs, and their revisions.
        let inProgress = Resume(
            metaId: movieA.id,
            videoId: movieA.id,
            kind: "movie",
            name: movieA.name,
            poster: nil,
            background: nil,
            season: nil,
            episode: nil,
            episodeTitle: nil,
            position: 420,
            duration: 3600,
            streamJson: "",
            updatedAt: 1_700_000_000_000
        )
        try client.saveProgress(resume: inProgress)
        model.reloadLocalState()

        // In-progress resumes appear in both continueWatching and watchHistory.
        #expect(model.continueWatchingMetaIDs.contains(movieA.id))
        #expect(model.watchHistoryMetaIDs.contains(movieA.id))
        #expect(model.continueWatchingRevision > cwRev0)
        #expect(model.watchHistoryRevision > histRev0)

        let cwRev1 = model.continueWatchingRevision
        let histRev1 = model.watchHistoryRevision
        model.markWatched(resume: inProgress)

        #expect(!model.continueWatchingMetaIDs.contains(movieA.id))
        #expect(model.watchHistoryMetaIDs.contains(movieA.id))
        #expect(model.continueWatchingRevision > cwRev1)
        #expect(model.watchHistoryRevision > histRev1)

        let histRev2 = model.watchHistoryRevision
        model.markUnwatched(videoId: movieA.id)

        #expect(!model.watchHistoryMetaIDs.contains(movieA.id))
        #expect(!model.continueWatchingMetaIDs.contains(movieA.id))
        #expect(model.watchHistoryRevision > histRev2)

        // Playlist mutations bump playlistsRevision monotonically.
        let playlist = try model.createPlaylist(name: "Weekend Queue", firstCard: movieA)
        #expect(model.playlistsRevision > plRev0)
        let plRev1 = model.playlistsRevision
        try model.renamePlaylist(id: playlist.id, name: "Watchlist")
        #expect(model.playlistsRevision > plRev1)
        let plRev2 = model.playlistsRevision
        try model.deletePlaylist(id: playlist.id)
        #expect(model.playlistsRevision > plRev2)

        // Download start and deletion bump downloadsRevision monotonically.
        let dlSource = Source(
            addon: "Test",
            label: "1080p",
            text: movieB.name,
            url: "https://media.example.com/sintel.mkv",
            headers: [],
            otherEpisode: false,
            streamJson: "{}"
        )
        let dlRequest = SourceSheetRequest(card: movieB, videoId: movieB.id)
        _ = try model.startDownload(source: dlSource, request: dlRequest)
        #expect(model.downloadsRevision > dlRev0)
        #expect(model.downloadForVideo(movieB.id) != nil)

        let dlRev1 = model.downloadsRevision
        model.pauseDownload(id: movieB.id)
        model.deleteDownload(id: movieB.id)
        #expect(model.downloadsRevision > dlRev1)
        #expect(model.downloadForVideo(movieB.id) == nil)

        // Playback-only settings (playbackSpeed, timeDisplay) must NOT mutate or invalidate appearancePreferences.
        let initialAppearance = model.appearancePreferences
        let playbackInvalidated = OSAllocatedUnfairLock(initialState: false)
        withObservationTracking {
            _ = model.appearancePreferences
        } onChange: {
            playbackInvalidated.withLock { $0 = true }
        }

        var playbackDraft = model.settings
        playbackDraft.playbackSpeed = 1.5
        playbackDraft.timeDisplay = "remaining"
        model.saveSettings(playbackDraft)

        #expect(model.settings.playbackSpeed == 1.5)
        #expect(model.settings.timeDisplay == "remaining")
        #expect(model.appearancePreferences == initialAppearance)
        #expect(playbackInvalidated.withLock { $0 } == false)

        // Appearance mutations DO update and notify observers of appearancePreferences.
        let appearanceInvalidated = OSAllocatedUnfairLock(initialState: false)
        withObservationTracking {
            _ = model.appearancePreferences
        } onChange: {
            appearanceInvalidated.withLock { $0 = true }
        }

        var appearanceDraft = model.settings
        appearanceDraft.accentColor = "#30D158"
        appearanceDraft.colorScheme = "light"
        appearanceDraft.cardSize = "large"
        appearanceDraft.reduceMotion = "on"
        model.saveSettings(appearanceDraft)

        #expect(appearanceInvalidated.withLock { $0 } == true)
        #expect(model.appearancePreferences.accentColor == "#30D158")
        #expect(model.appearancePreferences.resolvedColorScheme == .light)
        #expect(model.appearancePreferences.cardStyle.posterWidth == 132)
        #expect(model.appearancePreferences.motionReduced(system: false) == true)
    }

    @Test("PolarPlayerController PlayerClockState stays consistent with forwarding getters and threshold flags")
    @MainActor
    func playerClockStateAndThresholdFlags() async throws {
        // Standalone PlayerClockState defaults to zero.
        let standalone = PlayerClockState()
        #expect(standalone.position == 0)
        #expect(standalone.duration == 0)
        #expect(standalone.bufferedPosition == 0)

        let wavURL = try makeSilentWavFile(durationSeconds: 10)
        defer { try? FileManager.default.removeItem(at: wavURL) }

        let fakeClient = FakePlayerClockClient(
            localMediaURL: wavURL.absoluteString,
            segments: SkipSegments(
                intro: nil,
                recap: nil,
                outro: SkipSpan(start: 5.0, end: 10.0),
                postCredits: SkipSpan(start: 6.0, end: 8.5)
            )
        )

        let controller = PolarPlayerController(preferLibmpv: false, bundle: .main)
        defer { controller.close() }
        controller.preferences.autoSkipIntro = false
        controller.preferences.autoSkipRecap = false
        controller.preferences.seekPreviews = false
        controller.preferences.autoplayNext = false

        // Initial zeroes and forwarding consistency.
        #expect(controller.clock.position == 0 && controller.position == 0)
        #expect(controller.clock.duration == 0 && controller.duration == 0)
        #expect(controller.clock.bufferedPosition == 0 && controller.bufferedPosition == 0)
        #expect(controller.hasKnownDuration == false)
        #expect(controller.inPostCreditsWindow == false)

        // Seeking updates clock.position & controller.position while keeping discrete threshold flags quiet.
        let clockPositionChanged = OSAllocatedUnfairLock(initialState: false)
        withObservationTracking {
            _ = controller.clock.position
        } onChange: {
            clockPositionChanged.withLock { $0 = true }
        }
        let thresholdQuiet = OSAllocatedUnfairLock(initialState: false)
        withObservationTracking {
            _ = controller.hasKnownDuration
            _ = controller.inPostCreditsWindow
        } onChange: {
            thresholdQuiet.withLock { $0 = true }
        }

        controller.seek(to: 25.0)
        #expect(clockPositionChanged.withLock { $0 } == true)
        #expect(thresholdQuiet.withLock { $0 } == false)
        #expect(controller.clock.position == 25.0)
        #expect(controller.position == controller.clock.position)

        controller.seek(by: 10.0)
        #expect(controller.clock.position == 35.0)
        #expect(controller.position == controller.clock.position)

        // Start playback via FakePlayerClockClient so AVPlayer loads the local 10s silent WAV
        // and hydrates postCredits [6.0, 8.5) without any network I/O.
        let card = Card(id: "tt0000601", kind: "movie", name: "Clock Test Clip", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)
        let source = Source(
            addon: "Test",
            label: "PCM",
            text: "Clock Test Clip",
            url: "https://media.example.com/clock-test.wav",
            headers: [],
            otherEpisode: false,
            streamJson: "{}"
        )
        let request = PlaybackSessionRequest(card: card, videoId: "tt0000601", source: source, episodes: [])
        controller.start(request: request, client: fakeClient, fresh: true)
        #expect(controller.hasKnownDuration == false)
        #expect(controller.inPostCreditsWindow == false)

        for _ in 0..<160 {
            if controller.hasKnownDuration && controller.skipSegments != nil {
                break
            }
            try? await Task.sleep(for: .milliseconds(25))
        }
        controller.setPaused(true)

        #expect(controller.hasKnownDuration == true)
        #expect(abs(controller.clock.duration - 10.0) < 0.5)
        #expect(controller.duration == controller.clock.duration)
        #expect(controller.bufferedPosition == controller.clock.bufferedPosition)
        #expect(controller.clock.bufferedPosition >= 0)

        // Verify inPostCreditsWindow flips strictly on [6.0, 8.5) boundary crossings.
        controller.seek(to: 2.0)
        #expect(controller.clock.position == 2.0 && controller.position == 2.0)
        #expect(controller.inPostCreditsWindow == false)

        let flippedBeforeBoundary = OSAllocatedUnfairLock(initialState: false)
        withObservationTracking {
            _ = controller.inPostCreditsWindow
        } onChange: {
            flippedBeforeBoundary.withLock { $0 = true }
        }
        controller.seek(to: 5.95)
        #expect(controller.clock.position == 5.95 && controller.position == 5.95)
        #expect(controller.inPostCreditsWindow == false)
        #expect(flippedBeforeBoundary.withLock { $0 } == false)

        let flippedOnEnter = OSAllocatedUnfairLock(initialState: false)
        withObservationTracking {
            _ = controller.inPostCreditsWindow
        } onChange: {
            flippedOnEnter.withLock { $0 = true }
        }
        controller.seek(to: 6.0)
        #expect(controller.clock.position == 6.0 && controller.position == 6.0)
        #expect(controller.inPostCreditsWindow == true)
        #expect(flippedOnEnter.withLock { $0 } == true)

        // Staying inside [6.0, 8.5) does not re-invalidate inPostCreditsWindow observers.
        let flippedInsideWindow = OSAllocatedUnfairLock(initialState: false)
        withObservationTracking {
            _ = controller.inPostCreditsWindow
        } onChange: {
            flippedInsideWindow.withLock { $0 = true }
        }
        controller.seek(to: 7.25)
        #expect(controller.clock.position == 7.25 && controller.position == 7.25)
        #expect(controller.inPostCreditsWindow == true)
        #expect(flippedInsideWindow.withLock { $0 } == false)

        // Exact end boundary (8.5) is exclusive and flips inPostCreditsWindow back to false.
        let flippedOnExit = OSAllocatedUnfairLock(initialState: false)
        withObservationTracking {
            _ = controller.inPostCreditsWindow
        } onChange: {
            flippedOnExit.withLock { $0 = true }
        }
        controller.seek(to: 8.5)
        #expect(controller.clock.position == 8.5 && controller.position == 8.5)
        #expect(controller.inPostCreditsWindow == false)
        #expect(flippedOnExit.withLock { $0 } == true)

        // Seeking beyond known duration clamps to clock.duration consistently.
        controller.seek(to: 999.0)
        #expect(abs(controller.clock.position - controller.duration) < 0.001)
        #expect(controller.position == controller.clock.position)

        // Starting a fresh unloaded request resets clock & discrete threshold flags cleanly.
        controller.preferences.resume = true
        controller.preferences.resumeRewind = 5
        let resetRequest = PlaybackSessionRequest(
            card: card,
            videoId: "tt0000602",
            source: source,
            resumeAt: 120,
            episodes: []
        )
        controller.start(request: resetRequest, client: nil, fresh: true)
        #expect(controller.hasKnownDuration == false)
        #expect(controller.inPostCreditsWindow == false)
        #expect(controller.clock.duration == 0 && controller.duration == 0)
        #expect(controller.clock.bufferedPosition == 0 && controller.bufferedPosition == 0)
        #expect(controller.clock.position == 115 && controller.position == 115)

        withExtendedLifetime(fakeClient) {}
    }
}
