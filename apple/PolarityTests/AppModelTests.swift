import Foundation
import PolarKit
import SwiftUI
import Testing
import UIKit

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

    @Test("SourceFilterState handles soft sorting, tag aliases, resolution buckets, and facets")
    func sourceFilteringAdvancedMatrix() {
        #expect(SourceFilterState.sort(fromSetting: "best") == .best)
        #expect(SourceFilterState.sort(fromSetting: "quality") == .quality)
        #expect(SourceFilterState.sort(fromSetting: "sizeDesc") == .sizeDesc)
        #expect(SourceFilterState.sort(fromSetting: "sizeAsc") == .sizeAsc)
        #expect(SourceFilterState.sort(fromSetting: "unknown") == .best)
        #expect(SourceFilterState.languageLabel("multi") == "Multi-audio")

        let q1440 = SourceQualityInfo(
            resolution: 1440,
            hdr: false,
            hdr10Plus: true,
            dolbyVision: true,
            codec: "x265",
            sizeBytes: 6_000_000_000,
            lowQualitySource: false,
            languages: [],
            tags: ["10bit", "DTS:X", "7.1", "IMAX"],
            source: "BluRay"
        )
        #expect(SourceFilterState.resolutionOf(q1440) == .fhd)
        #expect(SourceFilterState.languagesOf(q1440) == ["en"])
        let tags1440 = Set(SourceFilterState.tagsOf(q1440))
        #expect(tags1440.contains("dv"))
        #expect(tags1440.contains("hdr10+"))
        #expect(tags1440.contains("hdr"))
        #expect(tags1440.contains("hevc"))
        #expect(tags1440.contains("10-bit"))
        #expect(tags1440.contains("dts:x"))
        #expect(tags1440.contains("7.1"))
        #expect(tags1440.contains("imax"))

        let qSD = SourceQualityInfo(
            resolution: 480,
            hdr: false,
            hdr10Plus: false,
            dolbyVision: false,
            codec: "x264",
            sizeBytes: 900_000_000,
            lowQualitySource: false,
            languages: ["fr"],
            tags: ["5.1", "DTS-HD", "TrueHD", "3D"],
            source: "WEB-DL"
        )
        #expect(SourceFilterState.resolutionOf(qSD) == .other)
        let tagsSD = Set(SourceFilterState.tagsOf(qSD))
        #expect(tagsSD.contains("h.264"))
        #expect(tagsSD.contains("5.1"))
        #expect(tagsSD.contains("dts-hd"))
        #expect(tagsSD.contains("truehd"))
        #expect(tagsSD.contains("3d"))

        let makeItem: (String, SourceQualityInfo, Bool) -> ScoredSourceItem = { addon, q, otherEp in
            ScoredSourceItem(
                source: Source(
                    addon: addon,
                    label: "Stream",
                    text: "Open Film",
                    url: "https://media.example.com/film.mkv",
                    headers: [],
                    otherEpisode: otherEp,
                    streamJson: ""
                ),
                quality: q,
                score: 50,
                rankPosition: 1,
                reasons: []
            )
        }

        let items = [
            makeItem("Addon A", q1440, false),
            makeItem("Addon B", qSD, false),
            makeItem("Addon A", qSD, true),
        ]

        // Soft filter mode (`hideNonMatching = false`) keeps non-matching items after matching ones,
        // while strict filters (exactEpisode, addon, resolution) still exclude items.
        var soft = SourceFilterState()
        soft.hideNonMatching = false
        soft.exactEpisode = true
        soft.language = "fr"
        soft.origin = "WEB-DL"
        #expect(soft.secondaryCount == 3)
        #expect(soft.isActive == true)
        let softResult = soft.apply(to: items)
        #expect(softResult.count == 2)
        #expect(softResult[0].source.addon == "Addon B")
        #expect(softResult[1].source.addon == "Addon A")

        // Quality sort ranks higher resolution first, then larger size.
        var byQuality = SourceFilterState()
        byQuality.sort = .quality
        let qSorted = byQuality.apply(to: items)
        #expect(qSorted.first?.quality.resolution == 1440)

        var bySizeDesc = SourceFilterState()
        bySizeDesc.sort = .sizeDesc
        #expect(bySizeDesc.apply(to: items).first?.quality.sizeBytes == 6_000_000_000)

        let facets = SourceFacets(items: items, filter: SourceFilterState())
        #expect(facets.addons.map(\.key) == ["Addon A", "Addon B"])
        #expect(facets.origins.count == 2)
    }

    @Test("SourceFilterState.defaultFilter applies auto tags safely and supports AV2, multi audio, and size tolerance")
    func sourceFilteringDefaultFilterAv2AndTolerance() {
        let makeItem: (String, [String], [String], UInt64?) -> ScoredSourceItem = { codec, tags, langs, bytes in
            ScoredSourceItem(
                source: Source(
                    addon: "Example Add-on",
                    label: "1080p",
                    text: "Open Film",
                    url: "https://media.example.com/film.mkv",
                    headers: [],
                    otherEpisode: false,
                    streamJson: ""
                ),
                quality: SourceQualityInfo(
                    resolution: 1080,
                    hdr: false,
                    hdr10Plus: false,
                    dolbyVision: false,
                    codec: codec,
                    sizeBytes: bytes,
                    lowQualitySource: false,
                    languages: langs,
                    tags: tags,
                    source: "WEB-DL"
                ),
                score: 50,
                rankPosition: 1,
                reasons: []
            )
        }

        let items = [
            makeItem("av2", ["Atmos"], ["multi"], 2_040_000_000), // 2.04 GB (within ±0.05 GB of 2 GB preset)
            makeItem("hevc", [], ["es"], 5_000_000_000),
        ]

        #expect(Set(SourceFilterState.tagsOf(items[0].quality)).contains("av2"))

        var settings = PolarSettingsDocument()
        settings.sourceSort = "sizeDesc"
        settings.sourceFiltersHide = true
        // "av2" matches item[0], "remux" matches nothing and must be skipped so list stays playable.
        settings.sourceAutoTags = ["av2", "remux"]
        let def = SourceFilterState.defaultFilter(for: items, settings: settings)
        #expect(def.sort == .sizeDesc)
        #expect(def.tags == ["av2"])
        #expect(def.apply(to: items).count == 1)

        // Size tolerance: 2.04 GB passes "Under 2 GB" preset (0..2 GB ±0.05 GB).
        var sizeFilter = SourceFilterState()
        sizeFilter.size = SourceFilterState.sizePresets[0]
        #expect(sizeFilter.apply(to: items).count == 1)

        // Multi-audio increments every explicit language facet count.
        let facets = SourceFacets(items: items, filter: SourceFilterState())
        let esFacet = facets.languages.first { $0.key == "es" }
        #expect(esFacet?.count == 2)
    }

    @Test("Model conversions and computed properties clamp progress and format episode subtitles")
    func modelConversionsAndProgressMath() {
        let card = Card(
            id: "tt0000100",
            kind: "movie",
            name: "Big Buck Bunny",
            poster: "https://media.example.com/poster.jpg",
            background: nil,
            logo: nil,
            releaseInfo: "2008",
            rating: "7.5"
        )
        let saved = card.asSavedTitle
        #expect(saved.id == "tt0000100")
        #expect(saved.asCard.name == "Big Buck Bunny")

        let resumeMid = Resume(
            metaId: "tt0000200",
            videoId: "tt0000200:1:2",
            kind: "series",
            name: "Open Series",
            poster: nil,
            background: nil,
            season: 1,
            episode: 2,
            episodeTitle: "Second Act",
            position: 300,
            duration: 1200,
            streamJson: "",
            updatedAt: 10
        )
        #expect(resumeMid.progressFraction == 0.25)
        #expect(resumeMid.episodeSubtitle == "S1E2 · Second Act")
        #expect(resumeMid.asCard.id == "tt0000200")

        let resumeZeroDuration = Resume(
            metaId: "tt0000200",
            videoId: "tt0000200:1:3",
            kind: "series",
            name: "Open Series",
            poster: nil,
            background: nil,
            season: 1,
            episode: 3,
            episodeTitle: "",
            position: 50,
            duration: 0,
            streamJson: "",
            updatedAt: 11
        )
        #expect(resumeZeroDuration.progressFraction == 0)
        #expect(resumeZeroDuration.episodeSubtitle == "S1E3")

        let resumeOverflow = Resume(
            metaId: "tt0000201",
            videoId: "tt0000201",
            kind: "movie",
            name: "Sintel",
            poster: nil,
            background: nil,
            season: nil,
            episode: nil,
            episodeTitle: nil,
            position: 900,
            duration: 600,
            streamJson: "",
            updatedAt: 12
        )
        #expect(resumeOverflow.progressFraction == 1.0)
        #expect(resumeOverflow.episodeSubtitle == nil)

        let entryFallback = PlaylistEntry(id: "tt0000300", kind: "movie", name: nil, poster: nil)
        #expect(entryFallback.asCard.name == "tt0000300")

        let animeCard = AnimeCard(
            id: "tt0000400",
            kind: "series",
            name: "Example Anime",
            titleEnglish: "Example Anime",
            titleRomaji: nil,
            titleNative: nil,
            poster: nil,
            background: nil,
            description: nil,
            year: 2024,
            score: 8.6,
            genres: ["Action"],
            format: "TV",
            status: "FINISHED",
            episodes: 12,
            duration: 24,
            seasonHint: 1,
            seasonLabel: "Season 1",
            airingAt: nil,
            airingEpisode: nil,
            airingLabel: nil,
            malId: nil,
            anilistId: nil,
            kitsuId: nil,
            mature: false,
            posterFallback: "https://media.example.com/anilist.jpg",
            logo: "https://media.example.com/logo.png"
        )
        let convertedAnime = animeCard.asCard
        #expect(convertedAnime.releaseInfo == "2024")
        #expect(convertedAnime.rating == "8.6")
        #expect(convertedAnime.logo == "https://media.example.com/logo.png")

        let doneDownload = OfflineDownload(
            id: "tt0000100:1:1",
            metaId: "tt0000100",
            kind: "series",
            name: "Open Series",
            poster: nil,
            background: nil,
            season: 1,
            episode: 1,
            episodeTitle: "Pilot",
            quality: "1080p",
            url: "https://media.example.com/ep1.mkv",
            file: "/tmp/ep1.mkv",
            received: 0,
            total: nil,
            state: .done,
            error: nil,
            addedAt: 1
        )
        #expect(doneDownload.progressFraction == 1.0)
        #expect(doneDownload.episodeSubtitle == "S1E1 · Pilot")
        let dlReq = doneDownload.asPlaybackRequest(resumeAt: 45)
        #expect(dlReq.source.url.hasPrefix("file://"))
        #expect(dlReq.resumeAt == 45)
        #expect(dlReq.source.label == "1080p")

        let partialDownload = OfflineDownload(
            id: "tt0000100:1:2",
            metaId: "tt0000100",
            kind: "series",
            name: "Open Series",
            poster: nil,
            background: nil,
            season: nil,
            episode: nil,
            episodeTitle: nil,
            quality: "",
            url: "https://media.example.com/ep2.mkv",
            file: "/tmp/ep2.mkv",
            received: 250,
            total: 1000,
            state: .downloading,
            error: nil,
            addedAt: 2
        )
        #expect(partialDownload.progressFraction == 0.25)
        #expect(partialDownload.asPlaybackRequest().source.label == "Offline")
    }

    @Test("AppModel ignores blank searches, invalid deep links, and routes all tab deep links")
    @MainActor
    func searchWhitespaceAndDeepLinkEdgeCases() throws {
        let (root, model) = try makeModel()
        defer { try? FileManager.default.removeItem(at: root) }

        model.recordSearch("   \n\t  ")
        #expect(model.recentSearches.isEmpty)

        // Short/invalid party code and invalid TV code must not open sheets.
        model.handleDeepLink(URL(string: "polarity://party/AB12")!)
        #expect(model.showingWatchParty == false)
        #expect(model.pendingPartyCode == nil)

        model.handleDeepLink(URL(string: "polarity://tv-sign-in?code=INVALID0")!)
        #expect(model.showingSettings == false)
        #expect(model.pendingTvCode == nil)

        // Query-param party code works as well as path component.
        model.handleDeepLink(URL(string: "polarity://party?code=ab-34-ef")!)
        #expect(model.showingWatchParty == true)
        #expect(model.pendingPartyCode == "AB34EF")

        model.handleDeepLink(URL(string: "polarity://discover")!)
        #expect(model.selectedTab == .discover)

        model.handleDeepLink(URL(string: "polarity://home")!)
        #expect(model.selectedTab == .home)

        // Unrecognized URL scheme leaves app state unchanged while still recording lastDeepLink.
        let unknown = URL(string: "unknownscheme://foo/bar")!
        model.handleDeepLink(unknown)
        #expect(model.lastDeepLink == unknown)
        #expect(model.selectedTab == .home)
    }

    @Test("AppModel applies persisted Start Page preference once on launch")
    @MainActor
    func startPageAppliedOnLaunch() throws {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("polarity-startpage-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = ClientPaths(
            dataDir: root.appendingPathComponent("data", isDirectory: true).path,
            cacheDir: root.appendingPathComponent("cache", isDirectory: true).path,
            downloadsDir: root.appendingPathComponent("downloads", isDirectory: true).path
        )
        let client = try PolarClient(paths: paths, secrets: InMemoryKeychainStore(), events: nil)
        let suite = "polarity.startpage.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!

        let writer = AppModel(client: client, defaults: defaults)
        var draft = writer.settings
        draft.startPage = "movies"
        writer.saveSettings(draft)

        let relaunched = AppModel(client: client, defaults: defaults)
        #expect(relaunched.selectedTab == .home)
        #expect(relaunched.pendingHomeFilter == "movies")

        var animeDraft = relaunched.settings
        animeDraft.startPage = "anime"
        relaunched.saveSettings(animeDraft)

        let animeLaunch = AppModel(client: client, defaults: defaults)
        #expect(animeLaunch.selectedTab == .anime)
    }
}

@Suite("DesignSystem & TitleDrawer State Tests")
struct DesignSystemTests {
    @Test("TitleDrawerCoordinator manages stack open, push, pop, and close lifecycle")
    @MainActor
    func titleDrawerStackLifecycle() {
        let drawer = TitleDrawerCoordinator()
        #expect(!drawer.isPresented)
        #expect(!drawer.canGoBack)
        #expect(drawer.topEntry == nil)

        let first = Card(id: "tt0000001", kind: "movie", name: "Big Buck Bunny", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)
        let second = Card(id: "tt0000002", kind: "movie", name: "Sintel", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)
        let box = ScreenFrameBox()
        box.hidden = true
        let origin = TitleDrawerOrigin(frame: CGRect(x: 10, y: 20, width: 100, height: 150), imageURL: nil, box: box)

        drawer.open(card: first, origin: origin)
        #expect(drawer.isPresented)
        #expect(drawer.openCount == 1)
        #expect(!drawer.canGoBack)
        #expect(drawer.topEntry?.card.id == "tt0000001")

        drawer.push(card: second)
        #expect(drawer.canGoBack)
        #expect(drawer.stack.count == 2)
        #expect(drawer.topEntry?.card.id == "tt0000002")

        drawer.pop()
        #expect(!drawer.canGoBack)
        #expect(!drawer.isClosing)
        #expect(drawer.topEntry?.card.id == "tt0000001")

        drawer.pop()
        #expect(drawer.isClosing)

        drawer.finishClose()
        #expect(!drawer.isPresented)
        #expect(!drawer.isClosing)
        #expect(drawer.origin == nil)
        #expect(box.hidden == false)
    }

    @Test("PolarMotion.edge computes directional slide edges accurately")
    func motionEdgeDirection() {
        let items = ["Saved", "Watching", "History", "Playlists"]
        #expect(PolarMotion.edge(from: "Saved", to: "History", in: items) == .trailing)
        #expect(PolarMotion.edge(from: "Playlists", to: "Saved", in: items) == .leading)
        #expect(PolarMotion.edge(from: "Watching", to: "Watching", in: items) == .trailing)
    }

    @Test("PolarSettingsDocument derives cardStyle, spoilerStyle, and motionReduced cleanly")
    func preferencesDerivation() {
        var doc = PolarSettingsDocument()
        doc.cardSize = "small"
        doc.showCardRatings = true
        doc.ratingsEnabled = false
        doc.hideEpisodeThumbs = true
        doc.hideEpisodeDescriptions = true
        doc.reduceMotion = "on"

        #expect(doc.cardStyle.posterWidth == 94)
        #expect(doc.cardStyle.ratingsShown == false)
        #expect(doc.spoilerStyle.blurStills == true)
        #expect(doc.spoilerStyle.hideOverviews == true)
        #expect(doc.motionReduced(system: false) == true)

        doc.cardSize = "medium"
        #expect(doc.cardStyle.posterWidth == 110)

        doc.cardSize = "large"
        doc.ratingsEnabled = true
        doc.reduceMotion = "off"
        #expect(doc.cardStyle.posterWidth == 132)
        #expect(doc.cardStyle.ratingsShown == true)
        #expect(doc.motionReduced(system: true) == false)

        doc.reduceMotion = "system"
        #expect(doc.motionReduced(system: true) == true)
        #expect(doc.motionReduced(system: false) == false)

        #expect(PolarRadii.poster == 6)
        #expect(PolarRadii.chip == 11)
        #expect(PolarRadii.hero == 14)
    }

    @Test("PolarFont resolves bundled PostScript face names across all weights")
    func polarFontWeights() {
        #expect(PolarFont.faceName(for: .regular) == "PolaritySans-Regular")
        #expect(PolarFont.faceName(for: .medium) == "PolaritySans-Medium")
        #expect(PolarFont.faceName(for: .semibold) == "PolaritySans-SemiBold")
        #expect(PolarFont.faceName(for: .bold) == "PolaritySans-Bold")
        #expect(PolarFont.faceName(for: .heavy) == "PolaritySans-ExtraBold")
        #expect(PolarFont.faceName(for: .black) == "PolaritySans-ExtraBold")
    }

    @Test("ArtTintExtractor extracts cinematic hues and falls back to obsidianFallback for sickly olive/neutral art")
    func artTintExtraction() {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let redImage = UIGraphicsImageRenderer(size: CGSize(width: 48, height: 48), format: format).image { ctx in
            UIColor(red: 0.85, green: 0.12, blue: 0.15, alpha: 1).setFill()
            ctx.fill(CGRect(x: 0, y: 0, width: 48, height: 48))
        }
        let tint = ArtTintExtractor.extractTint(from: redImage)
        #expect(tint != nil)
        if let tint {
            #expect(tint != .obsidianFallback)
            #expect(tint.darkRed > tint.darkBlue)
            #expect(tint.glowRed > tint.darkRed)
            #expect(tint.lightRed > 0.7)
        }

        // Sickly olive / yellow-green (54°–142°) must be rejected by the Smart Cinematic Color Filter.
        let oliveImage = UIGraphicsImageRenderer(size: CGSize(width: 48, height: 48), format: format).image { ctx in
            UIColor(red: 0.55, green: 0.62, blue: 0.14, alpha: 1).setFill()
            ctx.fill(CGRect(x: 0, y: 0, width: 48, height: 48))
        }
        #expect(ArtTintExtractor.extractTint(from: oliveImage) == .obsidianFallback)

        let blackImage = UIGraphicsImageRenderer(size: CGSize(width: 16, height: 16), format: format).image { ctx in
            UIColor.black.setFill()
            ctx.fill(CGRect(x: 0, y: 0, width: 16, height: 16))
        }
        let neutralTint = ArtTintExtractor.extractTint(from: blackImage)
        #expect(neutralTint == .obsidianFallback)
    }

    @Test("PolarColors provides adaptive light/dark tokens, 10 accents, contrast foregrounds, and spectra")
    func polarColorsAdaptiveAndAccents() {
        #expect(PolarColors.accents.count == 10)
        #expect(PolarColors.isValidHex("#5E5CE6") == true)
        #expect(PolarColors.isValidHex("5E5CE6") == false)
        #expect(PolarColors.isValidHex("#12345") == false)
        #expect(PolarColors.isValidHex("#GGGGGG") == false)

        #expect(PolarColors.resolveAccent(theme: "accent", accentColor: "#30d158") == "#30D158")
        #expect(PolarColors.resolveAccent(theme: "rose", accentColor: nil) == "#FF375F")
        #expect(PolarColors.resolveAccent(theme: "midnight", accentColor: nil) == "#0A84FF")
        #expect(PolarColors.resolveAccent(theme: nil, accentColor: "invalid") == PolarColors.defaultAccentHex)

        // Bright accents (yellow, teal) must get dark foreground ink; dark indigo gets white.
        #expect(PolarColors.accentForeground(forHex: "#FFD60A") != .white)
        #expect(PolarColors.accentForeground(forHex: "#64D2FF") != .white)
        #expect(PolarColors.accentForeground(forHex: "#5E5CE6") == .white)

        #expect(PolarColors.accentSpectrum(forHex: "#5E5CE6").count == 3)
        #expect(PolarColors.accentSpectrum(forHex: "#12AB89").count == 3)
        #expect(PolarColors.accentSpectrum(forHex: "#808080").count == 3)
        #expect(PolarColors.accentSpectrum(forHex: "bad").count == 3)

        // Adaptive canvas & ink must resolve differently in Light vs Dark trait collections.
        let darkTraits = UITraitCollection(userInterfaceStyle: .dark)
        let lightTraits = UITraitCollection(userInterfaceStyle: .light)
        let darkCanvas = UIColor(PolarColors.canvas).resolvedColor(with: darkTraits)
        let lightCanvas = UIColor(PolarColors.canvas).resolvedColor(with: lightTraits)
        #expect(darkCanvas != lightCanvas)

        let darkInk = UIColor(PolarColors.ink).resolvedColor(with: darkTraits)
        let lightInk = UIColor(PolarColors.ink).resolvedColor(with: lightTraits)
        #expect(darkInk != lightInk)
    }

    @Test("PolarLogoContrast evaluates WCAG contrast, logo geometry, and silhouette/halo decisions")
    func polarLogoContrastDecisions() {
        #expect(abs(PolarLogoContrast.contrast(1.0, 0.0) - 21.0) < 0.001)
        #expect(abs(PolarLogoContrast.contrast(0.5, 0.5) - 1.0) < 0.001)

        #expect(PolarLogoContrast.isLogoShaped(width: 240, height: 100, clearShare: 0.40) == true)
        #expect(PolarLogoContrast.isLogoShaped(width: 100, height: 100, clearShare: 0.50) == false)
        #expect(PolarLogoContrast.isLogoShaped(width: 240, height: 100, clearShare: 0.10) == false)

        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = false

        // Transparent wide logo with black text bar -> silhouette (white) on dark backdrop.
        let blackLogo = UIGraphicsImageRenderer(size: CGSize(width: 120, height: 50), format: format).image { ctx in
            UIColor.black.setFill()
            ctx.fill(CGRect(x: 20, y: 15, width: 80, height: 20))
        }
        let measuredBlack = PolarLogoContrast.measureInk(from: blackLogo)
        #expect(measuredBlack != nil)
        #expect(measuredBlack?.isShaped == true)
        #expect(measuredBlack?.metrics.isSingleInk == true)
        if let m = measuredBlack?.metrics {
            #expect(PolarLogoContrast.decideLook(ink: m, behind: PolarLogoContrast.darkPageLuminance, lightPage: false) == .silhouette)
            #expect(PolarLogoContrast.decideLook(ink: m, behind: PolarLogoContrast.lightPageLuminance, lightPage: true) == .asIs)
        }

        // Transparent wide logo with white text bar -> asIs on dark backdrop, silhouetteDark on light page.
        let whiteLogo = UIGraphicsImageRenderer(size: CGSize(width: 120, height: 50), format: format).image { ctx in
            UIColor.white.setFill()
            ctx.fill(CGRect(x: 20, y: 15, width: 80, height: 20))
        }
        if let m = PolarLogoContrast.measureInk(from: whiteLogo)?.metrics {
            #expect(PolarLogoContrast.decideLook(ink: m, behind: PolarLogoContrast.darkPageLuminance, lightPage: false) == .asIs)
            #expect(PolarLogoContrast.decideLook(ink: m, behind: PolarLogoContrast.lightPageLuminance, lightPage: true) == .silhouetteDark)
        }

        // Multicolor dark logo on dark backdrop triggers haloLight instead of collapsing to monochrome silhouette.
        let multiDarkLogo = UIGraphicsImageRenderer(size: CGSize(width: 120, height: 50), format: format).image { ctx in
            UIColor(red: 0.30, green: 0.02, blue: 0.02, alpha: 1).setFill()
            ctx.fill(CGRect(x: 20, y: 15, width: 40, height: 20))
            UIColor(red: 0.02, green: 0.02, blue: 0.35, alpha: 1).setFill()
            ctx.fill(CGRect(x: 60, y: 15, width: 40, height: 20))
        }
        if let m = PolarLogoContrast.measureInk(from: multiDarkLogo)?.metrics {
            #expect(m.isSingleInk == false)
            #expect(PolarLogoContrast.decideLook(ink: m, behind: PolarLogoContrast.darkPageLuminance, lightPage: false) == .haloLight)
        }

        // Backdrop luminance differs cleanly between dark and light page scrims.
        let brightBackdrop = UIGraphicsImageRenderer(size: CGSize(width: 64, height: 36), format: format).image { ctx in
            UIColor.white.setFill()
            ctx.fill(CGRect(x: 0, y: 0, width: 64, height: 36))
        }
        let darkBehind = PolarLogoContrast.measureBackdropLuminance(from: brightBackdrop, spot: .detail, lightPage: false)
        let lightBehind = PolarLogoContrast.measureBackdropLuminance(from: brightBackdrop, spot: .detail, lightPage: true)
        #expect(lightBehind > darkBehind)
    }

    @Test("PolarToastCenter presents, replaces, and dismisses toasts cleanly")
    @MainActor
    func toastCenterLifecycle() {
        let center = PolarToastCenter()
        #expect(center.current == nil)

        center.show("Saved to Library", tone: .success)
        #expect(center.current?.message == "Saved to Library")
        #expect(center.current?.tone == .success)

        center.show("Sync warning", tone: .warning)
        #expect(center.current?.message == "Sync warning")
        #expect(center.current?.tone == .warning)

        center.dismiss()
        #expect(center.current == nil)
    }

    @Test("PolarMotion physics helpers, PolarRadii.concentric, and PolarFont family switching")
    @MainActor
    func motionRadiiAndFontPreference() {
        #expect(PolarMotion.project(velocity: 0) == 0)
        #expect(PolarMotion.project(velocity: 500) > 0)
        #expect(PolarMotion.project(velocity: -500) < 0)

        let rb = PolarMotion.rubberband(overshoot: 100, dimension: 400)
        #expect(rb > 0 && rb < 100)
        #expect(PolarMotion.rubberband(overshoot: 100, dimension: 0) == 0)

        #expect(PolarRadii.concentric(outer: 12, inset: 6) == 6)
        #expect(PolarRadii.concentric(outer: 6, inset: 10) == 4)

        #expect(PolarFont.openDyslexicFaceName(bold: false) == "OpenDyslexic-Regular")
        #expect(PolarFont.openDyslexicFaceName(bold: true) == "OpenDyslexic-Bold")

        PolarFont.applyFontPreference("system")
        #expect(PolarFont.activeFamily == .system)
        PolarFont.applyFontPreference("polarity")
        #expect(PolarFont.activeFamily == .polarity)
    }

    @Test("AppleTVContinueWatchingCard.formatMetadata formats series, movie, hour, and minute edge cases")
    @MainActor
    func appleTVContinueWatchingMetadataFormatting() {
        #expect(
            AppleTVContinueWatchingCard<EmptyView>.formatMetadata(
                season: 1, episode: 2, position: 240, duration: 3600
            ) == "S1, E2 · 56m"
        )
        #expect(
            AppleTVContinueWatchingCard<EmptyView>.formatMetadata(
                season: 3, episode: 4, position: 0, duration: 5400
            ) == "S3, E4 · 1h 30m"
        )
        #expect(
            AppleTVContinueWatchingCard<EmptyView>.formatMetadata(
                season: nil, episode: nil, position: 0, duration: 3600
            ) == "1h"
        )
        #expect(
            AppleTVContinueWatchingCard<EmptyView>.formatMetadata(
                season: nil, episode: nil, position: 595, duration: 600
            ) == "1m"
        )
        #expect(
            AppleTVContinueWatchingCard<EmptyView>.formatMetadata(
                season: 1, episode: 1, position: 0, duration: 0
            ) == "S1, E1"
        )
        #expect(
            AppleTVContinueWatchingCard<EmptyView>.formatMetadata(
                season: nil, episode: nil, position: 0, duration: 0
            ) == ""
        )
    }
}
