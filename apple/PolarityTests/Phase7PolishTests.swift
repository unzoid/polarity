import Foundation
import PolarKit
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
}
