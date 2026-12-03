import Foundation
import PolarKit
import Testing

@Suite("Phase 2 AppModel & Source Filtering Tests")
struct AppModelTests {
    @MainActor
    private func makeModel() throws -> (URL, AppModel) {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("polarity-appmodel-\(UUID().uuidString)", isDirectory: true)
        let paths = ClientPaths(
            dataDir: root.appendingPathComponent("data", isDirectory: true).path,
            cacheDir: root.appendingPathComponent("cache", isDirectory: true).path,
            downloadsDir: root.appendingPathComponent("downloads", isDirectory: true).path
        )
        let client = try PolarClient(paths: paths, secrets: InMemoryKeychainStore(), events: nil)
        let suiteName = "polarity.tests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defaults.removePersistentDomain(forName: suiteName)
        let model = AppModel(client: client, defaults: defaults)
        return (root, model)
    }

    @Test("AppModel optimistically toggles library items and persists changes")
    @MainActor
    func optimisticLibraryToggle() throws {
        let (root, model) = try makeModel()
        defer { try? FileManager.default.removeItem(at: root) }

        let card = Card(
            id: "tt0000001",
            kind: "movie",
            name: "Big Buck Bunny",
            poster: nil,
            background: nil,
            logo: nil,
            releaseInfo: "2008",
            rating: "6.4"
        )
        #expect(!model.isSaved(card.id))
        #expect(model.toggleLibrary(card: card) == true)
        #expect(model.isSaved(card.id))
        #expect(model.library.first?.id == "tt0000001")

        #expect(model.toggleLibrary(card: card) == false)
        #expect(!model.isSaved(card.id))
        #expect(model.library.isEmpty)
    }

    @Test("AppModel deduplicates, caps, and clears recent searches")
    @MainActor
    func recentSearchesLifecycle() throws {
        let (root, model) = try makeModel()
        defer { try? FileManager.default.removeItem(at: root) }

        for i in 1...12 {
            model.recordSearch("Query \(i)")
        }
        #expect(model.recentSearches.count == 10)
        #expect(model.recentSearches.first == "Query 12")

        model.recordSearch("query 10")
        #expect(model.recentSearches.first == "query 10")
        #expect(model.recentSearches.count == 10)

        model.removeRecentSearch("query 10")
        #expect(!model.recentSearches.contains("query 10"))

        model.clearRecentSearches()
        #expect(model.recentSearches.isEmpty)
    }

    @Test("AppModel routes stremio:// and polarity://addon deep links to confirmation sheet")
    @MainActor
    func deepLinkAddonConfirmation() throws {
        let (root, model) = try makeModel()
        defer { try? FileManager.default.removeItem(at: root) }

        model.handleDeepLink(URL(string: "stremio://addon.example.com/manifest.json")!)
        #expect(model.showingSettings == true)
        #expect(model.pendingAddonURL == "https://addon.example.com/manifest.json")

        model.showingSettings = false
        model.pendingAddonURL = nil

        model.handleDeepLink(URL(string: "polarity://addon?url=https://addon.example.org/manifest.json")!)
        #expect(model.showingSettings == true)
        #expect(model.pendingAddonURL == "https://addon.example.org/manifest.json")
    }

    @Test("SourceFilterState filters on the ranker's quality: resolution, features, language, size, episode")
    func sourceFiltering() {
        let makeItem: (UInt16?, [String], [String], UInt64?, Bool, Bool) -> ScoredSourceItem = { res, tags, langs, bytes, hdr, otherEp in
            ScoredSourceItem(
                source: Source(
                    addon: "Example Add-on",
                    label: res.map { "\($0)p" } ?? "",
                    text: "Film",
                    url: "https://media.example.com/film.mkv",
                    headers: [],
                    otherEpisode: otherEp,
                    streamJson: ""
                ),
                quality: SourceQualityInfo(
                    resolution: res,
                    hdr: hdr,
                    hdr10Plus: false,
                    dolbyVision: false,
                    codec: nil,
                    sizeBytes: bytes,
                    lowQualitySource: false,
                    languages: langs,
                    tags: tags,
                    source: nil
                ),
                score: 50,
                rankPosition: 1,
                reasons: []
            )
        }

        let items = [
            makeItem(2160, ["Remux"], [], 30_000_000_000, true, false),
            makeItem(1080, ["Atmos"], ["it"], 4_000_000_000, false, false),
            makeItem(720, [], ["multi"], 1_000_000_000, false, false),
            makeItem(2160, [], [], nil, false, true),
        ]

        #expect(SourceFilterState().apply(to: items).count == 4)

        var uhd = SourceFilterState()
        uhd.resolution = .uhd
        #expect(uhd.apply(to: items).count == 2)
        uhd.tags = ["hdr"]
        #expect(uhd.apply(to: items).count == 1)
        uhd.tags = ["remux", "hdr"]
        #expect(uhd.apply(to: items).count == 1)

        var italian = SourceFilterState()
        italian.language = "it"
        // The Italian file and the multi-audio one.
        #expect(italian.apply(to: items).count == 2)

        var small = SourceFilterState()
        small.size = SourceFilterState.sizePresets[0]
        // Under 2 GB, and the one of unknown size.
        #expect(small.apply(to: items).count == 2)

        var exact = SourceFilterState()
        exact.exactEpisode = true
        #expect(exact.apply(to: items).count == 3)

        var bySize = SourceFilterState()
        bySize.sort = .sizeAsc
        #expect(bySize.apply(to: items).map(\.quality.sizeBytes) == [1_000_000_000, 4_000_000_000, 30_000_000_000, nil])

        let facets = SourceFacets(items: items, filter: SourceFilterState())
        #expect(facets.resolutions.map(\.label) == ["4K", "1080p", "720p"])
        #expect(facets.resolutions.first?.count == 2)
        #expect(facets.maxGB == 30)
    }
}
