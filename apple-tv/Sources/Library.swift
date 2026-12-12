import Foundation
import PolarKit
import SwiftUI
import UIKit
import VideoToolbox

/// One horizontal shelf of titles on Apple TV browse feeds.
struct TvRow: Identifiable, Hashable, Sendable {
    let id: String
    let title: String
    let cards: [Card]
    let isAnime: Bool
    /// True when this shelf is a personalized "Because you watched …" row backed by watch history.
    let isRecommendedFromWatched: Bool
    /// Title of the watched/saved seed item for personalized recommendation rows, if known.
    let recommendationSeedTitle: String?
    /// Underlying catalog media kind (`"movie"` or `"series"`), when known.
    let catalogKind: String?
    /// Underlying catalog identifier (`"trending"`, `"popular"`, `"recommend"`, etc.), when known.
    let catalogID: String?

    init(
        id: String,
        title: String,
        cards: [Card],
        isAnime: Bool = false,
        isRecommendedFromWatched: Bool = false,
        recommendationSeedTitle: String? = nil,
        catalogKind: String? = nil,
        catalogID: String? = nil
    ) {
        self.id = id
        self.title = title
        self.cards = cards
        self.isAnime = isAnime
        self.isRecommendedFromWatched = isRecommendedFromWatched
        self.recommendationSeedTitle = recommendationSeedTitle
        self.catalogKind = catalogKind
        self.catalogID = catalogID
    }
}

/// Cached rich metadata fetched lazily when a card is featured in the hero or dwells under focus.
struct TVEnrichedCardInfo: Equatable, Sendable {
    var card: Card
    var description: String?
    var genres: [String]
    var runtime: String?
    var seasonCount: Int?
    var episodeCount: Int?
    var imdbRating: String?
    var rottenTomatoes: Int?
    var metacritic: Int?
    var rated: String?
    var isAnime: Bool
    var seasonLabel: String?
    var airingLabel: String?
    /// Highest aired (or imminently airing) regular season number (> 0), when episodes are available.
    var latestSeasonNumber: Int? = nil
    /// Earliest parsed air date in `latestSeasonNumber`, when available.
    var latestSeasonPremiereDate: Date? = nil
    /// Most recent aired (or imminently airing) episode date in `latestSeasonNumber`, when available.
    var latestEpisodeAirDate: Date? = nil

    /// True when this series has multiple seasons and its latest aired season released recently
    /// (within the current or previous calendar year). Always `false` for movies and single-season shows.
    var hasNewSeason: Bool {
        Library.evaluateHasNewSeason(card: card, info: self)
    }

    var resolvedRating: String? {
        if let imdbRating, !imdbRating.isEmpty { return imdbRating }
        if let rating = card.rating, !rating.isEmpty { return rating }
        return nil
    }

    var primaryGenre: String? {
        genres.first.map { PolarCatalogL10n.genreLabel($0) }
    }

    /// Trimmed age certification token (e.g. `16+`, `TV-MA`) for `TVFactsLine`.
    var certification: String? {
        guard let rated else { return nil }
        let trimmed = rated.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    /// Plain white-star rating string (`★ 7.5`), stripped of any duplicate star prefix.
    var formattedRating: String? {
        guard let raw = resolvedRating else { return nil }
        let cleaned = raw
            .replacingOccurrences(of: "★", with: "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleaned.isEmpty else { return nil }
        return "★ \(cleaned)"
    }

    /// Deduplicated facts for `TVFactsLine` (omitting `certification`, which renders separately as `[cert]`).
    var factsParts: [String] {
        factsParts(prefix: [], includeRating: true, includeWatched: false)
    }

    /// Builds deduplicated ` · `-joined facts with an optional leading context prefix (e.g. CW progress)
    /// and optional trailing `Watched` status text (no duplicate rating, no age certification).
    func factsParts(
        prefix: [String],
        includeRating: Bool = true,
        includeWatched: Bool = false
    ) -> [String] {
        var result: [String] = []
        var seen: Set<String> = []
        if let cert = certification {
            seen.insert(cert.lowercased())
        }

        func appendUnique(_ raw: String?) {
            guard let raw else { return }
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { return }
            let key = trimmed.lowercased()
            guard seen.insert(key).inserted else { return }
            result.append(trimmed)
        }

        for item in prefix {
            appendUnique(item)
        }

        if !genres.isEmpty {
            let localized = genres.prefix(2).map { PolarCatalogL10n.genreLabel($0) }.joined(separator: ", ")
            appendUnique(localized)
        }
        appendUnique(card.releaseInfo)

        if let seasonCount, seasonCount > 0 {
            appendUnique(
                seasonCount == 1
                    ? L10n.Media.seasonNumber(season: 1)
                    : L10n.Media.seasons(count: seasonCount)
            )
        } else if let episodeCount, episodeCount > 0, card.kind == "series" {
            appendUnique(L10n.Media.episodes(count: episodeCount))
        } else {
            appendUnique(runtime)
        }

        if includeRating {
            appendUnique(formattedRating)
        }

        if includeWatched {
            appendUnique(L10n.AppleDetail.watched)
        }

        return result
    }

    /// Concise bullet-separated fact line for hero banners and inline metadata bars.
    var metadataParts: [String] {
        factsParts(prefix: [], includeRating: false, includeWatched: false)
    }
}

/// Canonical Play / Resume button labels & SF Symbols shared across Hero, Detail, and Rails (§3.3, §5.3).
enum PlayTargetLabel {
    struct Presentation: Equatable, Sendable {
        let title: String
        let systemImage: String
        let isResuming: Bool
    }

    /// Computes the Play/Resume presentation from an optional `Resume` and watched threshold.
    @MainActor
    static func presentation(
        for card: Card,
        resume: Resume?,
        watchedThreshold: Double = 0.92
    ) -> Presentation {
        _ = card
        if let resume,
           resume.duration > 0,
           resume.position > 0,
           resume.progressFraction < watchedThreshold {
            if let s = resume.season, let e = resume.episode {
                let code = L10n.Media.seasonEpisode(season: Int(s), episode: Int(e))
                let title = PolarL10n.format(
                    "apple_player.tvResumeEpisode",
                    defaultValue: "Resume %1$@",
                    code
                )
                return Presentation(title: title, systemImage: "arrow.counterclockwise", isResuming: true)
            }
            return Presentation(title: L10n.Detail.resume, systemImage: "arrow.counterclockwise", isResuming: true)
        }
        return Presentation(title: L10n.Detail.play, systemImage: "play.fill", isResuming: false)
    }

    /// Computes the Play/Resume presentation from a `PlayTargetInfo` returned by `PolarClient`.
    @MainActor
    static func presentation(for target: PlayTargetInfo) -> Presentation {
        let isResuming = (target.resumeAt ?? 0) > 0
        let icon = isResuming ? "arrow.counterclockwise" : "play.fill"
        if let s = target.season, let e = target.episode {
            let code = L10n.Media.seasonEpisode(season: Int(s), episode: Int(e))
            let title = isResuming
                ? PolarL10n.format("apple_player.tvResumeEpisode", defaultValue: "Resume %1$@", code)
                : PolarL10n.format("apple_player.tvPlayEpisode", defaultValue: "Play %1$@", code)
            return Presentation(title: title, systemImage: icon, isResuming: isResuming)
        }
        let fallback = isResuming ? L10n.Detail.resume : L10n.Detail.play
        let title = target.label.isEmpty ? fallback : target.label
        return Presentation(title: title, systemImage: icon, isResuming: isResuming)
    }

    /// Localized Play / Resume label text for a card and optional active resume.
    @MainActor
    static func label(for card: Card, resume: Resume?, watchedThreshold: Double = 0.92) -> String {
        presentation(for: card, resume: resume, watchedThreshold: watchedThreshold).title
    }
}

/// Shared application state for Apple TV: wraps one `PolarClient` from `PolarKit`, loads
/// Home / Shows / Movies / Anime shelves, manages Continue Watching, My List, Playlists,
/// Watched History, lazy focus-dwell metadata enrichment, and dominant-color ambient tinting.
@MainActor
final class Library: ObservableObject {
    /// `nil` only when `PolarClient` couldn't open its sandbox folders (`startProblem` says why).
    let client: PolarClient?
    let startProblem: String?
    /// Why the local data file couldn't be read at start (`client.storageProblem()`).
    let storageProblem: String?

    @Published private(set) var rows: [TvRow] = []
    @Published private(set) var showsRows: [TvRow] = []
    @Published private(set) var moviesRows: [TvRow] = []
    @Published private(set) var animeRows: [TvRow] = []

    @Published private(set) var continueWatching: [Resume] = []
    @Published private(set) var savedLibrary: [SavedTitle] = []
    @Published private(set) var savedIDs: Set<String> = []
    @Published private(set) var playlists: [PlaylistRecord] = []
    @Published private(set) var watchHistory: [Resume] = []
    @Published private(set) var watchedMetaIDs: Set<String> = []
    @Published private(set) var recentSearches: [String] = []

    @Published private(set) var settings: PolarSettingsDocument = PolarSettingsDocument()

    @Published private(set) var loading = false
    @Published private(set) var loadingShows = false
    @Published private(set) var loadingMovies = false
    @Published private(set) var loadingAnime = false
    @Published private(set) var animeError: String?

    /// Lazily populated rich metadata keyed by `card.id`.
    @Published private(set) var enrichedMeta: [String: TVEnrichedCardInfo] = [:]
    /// Live Top 10 ranks (`1...10`) keyed by `card.id` from Trending Movies and Trending Series.
    @Published private(set) var top10MovieRanks: [String: Int] = [:]
    @Published private(set) var top10SeriesRanks: [String: Int] = [:]
    /// Card IDs appearing inside personalized "Because you watched …" rows.
    @Published private(set) var recommendedFromWatchedIDs: Set<String> = []
    /// Subtle dominant-color ambient wash extracted from the focused hero or rail card.
    @Published private(set) var ambientTint: ArtTint = .obsidianFallback
    /// HSB-clamped (`saturation <= 0.55`, `brightness <= 0.45`) ambient wash color matching `ambientTint`.
    @Published private(set) var ambientColor: Color = ArtTint.obsidianFallback.tvDesaturatedColor

    private static let recentSearchesKey = "polar.tv.recentSearches"
    private static let maxRecentSearches = 10

    private var homeLoads = 0
    private var showsLoads = 0
    private var moviesLoads = 0
    private var animeLoads = 0

    private var homeLoadTask: Task<Void, Never>?
    private var showsLoadTask: Task<Void, Never>?
    private var moviesLoadTask: Task<Void, Never>?
    private var animeLoadTask: Task<Void, Never>?

    private var inFlightEnrich: Set<String> = []
    private var watchedRecommendationRowIDs: Set<String> = []
    private var recommendationSeedByRowID: [String: String] = [:]
    private var recommendationSeedByCardID: [String: String] = [:]
    private var ambientTintTask: Task<Void, Never>?
    private var lastAmbientURL: String?

    /// Curated genre order for Shows and Movies browse feeds when available from `PolarClient`.
    private static let preferredSeriesGenres = [
        "Drama", "Sci-Fi", "Crime", "Comedy", "Thriller",
        "Action", "Mystery", "Animation", "Fantasy", "Documentary",
    ]

    private static let preferredMovieGenres = [
        "Action", "Sci-Fi", "Thriller", "Drama", "Comedy",
        "Horror", "Adventure", "Animation", "Crime", "Mystery",
    ]

    init() {
        recentSearches = UserDefaults.standard.stringArray(forKey: Self.recentSearchesKey) ?? []
        do {
            let opened = try PolarClient.makeDefault()
            Library.configureAccountFromBundle(opened)
            client = opened
            startProblem = nil
            storageProblem = opened.storageProblem()
            refreshLocalState()
        } catch {
            client = nil
            startProblem = error.localizedDescription
            storageProblem = nil
        }
    }

    private static func configureAccountFromBundle(_ client: PolarClient) {
        if let config = Account.bundleConfiguration() {
            _ = client.configureAccount(url: config.url, publishableKey: config.key)
        }
    }

    /// Whether the Anime navigation tab should be displayed based on synced settings.
    var showAnimeTab: Bool {
        settings.tmdbAnimeCatalogs
    }

    /// Progress threshold at which an item counts as watched (`0.50...1.0`, default `0.92`).
    var watchedThresholdFraction: Double {
        Double(max(50, min(100, settings.watchedThreshold))) / 100.0
    }

    /// Returns the loaded shelves for a browse tab.
    func rows(for tab: TVTab) -> [TvRow] {
        switch tab {
        case .home: return rows
        case .shows: return showsRows
        case .movies: return moviesRows
        case .anime: return animeRows
        case .search, .myPolarity: return []
        }
    }

    /// Returns whether a browse tab is currently loading.
    func isLoading(tab: TVTab) -> Bool {
        switch tab {
        case .home: return loading
        case .shows: return loadingShows
        case .movies: return loadingMovies
        case .anime: return loadingAnime
        case .search, .myPolarity: return false
        }
    }

    /// Loads shelves lazily for the selected browse tab if not already cached, and eagerly ensures
    /// the active Hero card is enriched so synopsis, certification, and title logo are ready immediately.
    func loadTab(_ tab: TVTab) async {
        switch tab {
        case .home: await loadHome()
        case .shows: await loadShows()
        case .movies: await loadMovies()
        case .anime: await loadAnime()
        case .search, .myPolarity:
            refreshLocalState()
            return
        }
        if let hero = heroCard(for: tab) {
            await eagerlyEnrichHero(hero)
        }
    }

    /// Forces a reload of the selected browse tab.
    func reloadTab(_ tab: TVTab) async {
        switch tab {
        case .home: await reloadHome()
        case .shows: await reloadShows()
        case .movies: await reloadMovies()
        case .anime: await reloadAnime()
        case .search, .myPolarity: refreshLocalState()
        }
    }

    /// Picks a strong widescreen hero candidate for the given browse tab.
    func heroCard(for tab: TVTab) -> Card? {
        pickHeroCard(from: rows(for: tab), tab: tab)
    }

    private func pickHeroCard(from tabRows: [TvRow], tab: TVTab) -> Card? {
        for row in tabRows {
            if let withBackdrop = row.cards.first(where: {
                let resolved = resolvedCard(for: $0)
                return resolved.background?.isEmpty == false
            }) {
                return resolvedCard(for: withBackdrop)
            }
        }
        if let first = tabRows.first?.cards.first {
            return resolvedCard(for: first)
        }
        if tab == .home, let resume = continueWatching.first {
            return resolvedCard(for: resume.asCard)
        }
        return nil
    }

    /// Eagerly awaits `enrichCardIfNeeded` for the active Hero card up to `maxWait` so synopsis,
    /// metadata, age certification, and title logo are ready on the first rendered Hero frame.
    /// If the network takes longer than `maxWait`, enrichment keeps running in the background.
    private func eagerlyEnrichHero(_ card: Card, maxWait: Duration = .milliseconds(1800)) async {
        if let existing = enrichedMeta[card.id],
           existing.description != nil,
           existing.card.background != nil {
            return
        }
        let enrichTask = Task { @MainActor in
            await self.enrichCardIfNeeded(card)
        }
        await withTaskGroup(of: Void.self) { group in
            group.addTask {
                await enrichTask.value
            }
            group.addTask {
                try? await Task.sleep(for: maxWait)
            }
            _ = await group.next()
            group.cancelAll()
        }
    }

    // MARK: - Home Feed

    /// Loads Home's rows once; Continue Watching and My Polarity data come from the local store immediately.
    /// Runs the fetch in a `Library`-owned task so SwiftUI view/task cancellations during startup transitions
    /// never abort the initial load and leave Home stuck empty.
    func loadHome() async {
        guard rows.isEmpty else { return }
        if let existing = homeLoadTask {
            await existing.value
            return
        }
        await reloadHome()
    }

    /// Reloads Home shelves (index + personalized "Because you watched" + enabled add-on catalogs)
    /// and clears cached secondary tab feeds so profile switches reflect fresh recommendations/filters.
    func reloadHome() async {
        guard let client else { return }
        homeLoadTask?.cancel()
        showsLoadTask?.cancel()
        moviesLoadTask?.cancel()
        animeLoadTask?.cancel()
        showsLoadTask = nil
        moviesLoadTask = nil
        animeLoadTask = nil

        homeLoads += 1
        let load = homeLoads
        loading = true
        showsRows = []
        moviesRows = []
        animeRows = []
        animeError = nil
        refreshLocalState()

        let task = Task { @MainActor [weak self] in
            guard let self else { return }
            defer {
                if load == self.homeLoads {
                    self.loading = false
                    self.homeLoadTask = nil
                }
            }

            var merged: [TvRow] = []
            var trendingMovieCards: [Card]? = nil
            for attempt in 0..<2 {
                let shelves = client.homeShelves()
                let addonCatalogs = client.addonCatalogs()

                async let indexRowsTask = Self.fetchIndexRows(client: client, shelves: shelves)
                async let addonRowsTask = Self.fetchAddonRows(client: client, catalogs: addonCatalogs)
                async let trendingMoviesTask: [Card]? = try? await client.catalog(
                    kind: "movie",
                    id: "trending",
                    skip: 0,
                    genre: nil
                )

                let indexRows = await indexRowsTask
                let addonRows = await addonRowsTask
                trendingMovieCards = await trendingMoviesTask
                guard !Task.isCancelled, load == self.homeLoads else { return }

                merged = (indexRows + addonRows).filter { !$0.cards.isEmpty }
                if !merged.isEmpty || attempt == 1 {
                    break
                }
                try? await Task.sleep(for: .milliseconds(900))
                guard !Task.isCancelled, load == self.homeLoads else { return }
            }

            self.rebuildRecommendationIndex(from: merged)
            self.updateTop10Indexes(homeRows: merged, trendingMoviesOverride: trendingMovieCards)

            if let hero = self.pickHeroCard(from: merged, tab: .home) {
                self.updateAmbientTint(for: hero, immediate: true)
                await self.eagerlyEnrichHero(hero)
                guard !Task.isCancelled, load == self.homeLoads else { return }
            }

            self.rows = merged
        }
        homeLoadTask = task
        await task.value
    }

    // MARK: - Shows & Movies Feeds

    func loadShows() async {
        guard showsRows.isEmpty else { return }
        if let existing = showsLoadTask {
            await existing.value
            return
        }
        await reloadShows()
    }

    func reloadShows() async {
        guard let client else { return }
        showsLoadTask?.cancel()
        showsLoads += 1
        let load = showsLoads
        loadingShows = true

        let task = Task { @MainActor [weak self] in
            guard let self else { return }
            defer {
                if load == self.showsLoads {
                    self.loadingShows = false
                    self.showsLoadTask = nil
                }
            }
            let fetched = await Self.fetchKindFeed(
                client: client,
                kind: "series",
                preferredGenres: Self.preferredSeriesGenres
            )
            guard !Task.isCancelled, load == self.showsLoads else { return }
            self.updateTop10Indexes(showsRows: fetched)
            if let hero = self.pickHeroCard(from: fetched, tab: .shows) {
                await self.eagerlyEnrichHero(hero)
                guard !Task.isCancelled, load == self.showsLoads else { return }
            }
            self.showsRows = fetched
        }
        showsLoadTask = task
        await task.value
    }

    func loadMovies() async {
        guard moviesRows.isEmpty else { return }
        if let existing = moviesLoadTask {
            await existing.value
            return
        }
        await reloadMovies()
    }

    func reloadMovies() async {
        guard let client else { return }
        moviesLoadTask?.cancel()
        moviesLoads += 1
        let load = moviesLoads
        loadingMovies = true

        let task = Task { @MainActor [weak self] in
            guard let self else { return }
            defer {
                if load == self.moviesLoads {
                    self.loadingMovies = false
                    self.moviesLoadTask = nil
                }
            }
            let fetched = await Self.fetchKindFeed(
                client: client,
                kind: "movie",
                preferredGenres: Self.preferredMovieGenres
            )
            guard !Task.isCancelled, load == self.moviesLoads else { return }
            self.updateTop10Indexes(moviesRows: fetched)
            if let hero = self.pickHeroCard(from: fetched, tab: .movies) {
                await self.eagerlyEnrichHero(hero)
                guard !Task.isCancelled, load == self.moviesLoads else { return }
            }
            self.moviesRows = fetched
        }
        moviesLoadTask = task
        await task.value
    }

    // MARK: - Anime Feed

    func loadAnime() async {
        guard animeRows.isEmpty else { return }
        if let existing = animeLoadTask {
            await existing.value
            return
        }
        await reloadAnime()
    }

    func reloadAnime() async {
        guard let client else { return }
        animeLoadTask?.cancel()
        animeLoads += 1
        let load = animeLoads
        loadingAnime = true
        animeError = nil

        let restrictMature = currentProfileViewingLimit() != nil

        let task = Task { @MainActor [weak self] in
            guard let self else { return }
            defer {
                if load == self.animeLoads {
                    self.loadingAnime = false
                    self.animeLoadTask = nil
                }
            }

            async let homeFeedResult: AnimeHomeFeed? = try? await client.animeHome(includeEvergreen: true)
            async let todayResult: [AnimeCard]? = try? await client.animeSchedule(day: nil)

            let feed = await homeFeedResult
            let today = await todayResult
            guard !Task.isCancelled, load == self.animeLoads else { return }

            guard let feed else {
                self.animeRows = []
                self.animeError = L10n.Anime.loadErrorNow
                return
            }

            var nextEnriched = self.enrichedMeta
            func mapAnime(_ items: [AnimeCard]) -> [Card] {
                let filtered = restrictMature ? items.filter { !$0.mature } : items
                var out: [Card] = []
                out.reserveCapacity(filtered.count)
                for item in filtered {
                    let card = item.asCard
                    out.append(card)
                    if nextEnriched[card.id] == nil {
                        let scoreText = item.score.map { String(format: "%.1f", $0) }
                        let runtimeText: String? = item.duration.flatMap { mins -> String? in
                            guard mins > 0 else { return nil }
                            if mins >= 60 {
                                return L10n.Media.shortRuntimeHoursMinutes(hours: Int(mins / 60), minutes: Int(mins % 60))
                            }
                            return L10n.Media.shortRuntimeMinutes(minutes: Int(mins))
                        }
                        nextEnriched[card.id] = TVEnrichedCardInfo(
                            card: card,
                            description: item.description,
                            genres: item.genres,
                            runtime: runtimeText,
                            seasonCount: nil,
                            episodeCount: item.episodes.map(Int.init),
                            imdbRating: scoreText,
                            rottenTomatoes: nil,
                            metacritic: nil,
                            rated: nil,
                            isAnime: true,
                            seasonLabel: item.seasonLabel,
                            airingLabel: item.airingLabel
                        )
                    }
                }
                return out
            }

            var built: [TvRow] = []
            let trendingCards = mapAnime(feed.trending)
            if !trendingCards.isEmpty {
                built.append(TvRow(id: "anime/trending", title: L10n.Anime.trending, cards: trendingCards, isAnime: true))
            }
            let seasonCards = mapAnime(feed.season)
            if !seasonCards.isEmpty {
                built.append(TvRow(id: "anime/season", title: L10n.Anime.thisSeason, cards: seasonCards, isAnime: true))
            }
            if let today {
                let todayCards = mapAnime(today)
                if !todayCards.isEmpty {
                    built.append(TvRow(id: "anime/today", title: L10n.Anime.airingToday, cards: todayCards, isAnime: true))
                }
            }
            let popularCards = mapAnime(feed.popular)
            if !popularCards.isEmpty {
                built.append(TvRow(id: "anime/popular", title: L10n.Anime.popular, cards: popularCards, isAnime: true))
            }
            let topCards = mapAnime(feed.top)
            if !topCards.isEmpty {
                built.append(TvRow(id: "anime/top", title: L10n.Anime.topRated, cards: topCards, isAnime: true))
            }
            let movieCards = mapAnime(feed.movies)
            if !movieCards.isEmpty {
                built.append(TvRow(id: "anime/movies", title: L10n.Anime.movies, cards: movieCards, isAnime: true))
            }
            let upcomingCards = mapAnime(feed.upcoming)
            if !upcomingCards.isEmpty {
                built.append(TvRow(id: "anime/upcoming", title: L10n.Anime.upcoming, cards: upcomingCards, isAnime: true))
            }

            self.enrichedMeta = nextEnriched
            if let hero = self.pickHeroCard(from: built, tab: .anime) {
                await self.eagerlyEnrichHero(hero)
                guard !Task.isCancelled, load == self.animeLoads else { return }
            }
            self.animeRows = built
        }
        animeLoadTask = task
        await task.value
    }

    private func currentProfileViewingLimit() -> UInt8? {
        guard let status = client?.accountStatus(),
              let activeId = status.activeProfileId else { return nil }
        return status.profiles.first(where: { $0.id == activeId })?.viewingLimit
    }

    // MARK: - Shelf Fetchers

    private static func fetchIndexRows(client: PolarClient, shelves: [Shelf]) async -> [TvRow] {
        await withTaskGroup(of: (Int, TvRow?).self) { group in
            for (idx, shelf) in shelves.enumerated() {
                group.addTask {
                    let cards: [Card]?
                    switch shelf.kind {
                    case .catalog:
                        cards = try? await client.catalog(
                            kind: shelf.contentType,
                            id: shelf.catalogId,
                            skip: 0,
                            genre: shelf.genre
                        )
                    case .because:
                        if let seedId = shelf.seedId {
                            cards = try? await client.recommend(kind: shelf.contentType, id: seedId)
                        } else {
                            cards = nil
                        }
                    }
                    guard let cards, !cards.isEmpty else { return (idx, nil) }
                    let localizedTitle = PolarCatalogL10n.shelfTitle(shelf)
                    let watchedPrefix = "Because you watched "
                    let savedPrefix = "Because you saved "
                    let isFromWatched = shelf.kind == .because
                        && shelf.title.lowercased().hasPrefix(watchedPrefix.lowercased())
                    let seedTitle: String?
                    if shelf.kind == .because {
                        if shelf.title.lowercased().hasPrefix(watchedPrefix.lowercased()) {
                            let stripped = String(shelf.title.dropFirst(watchedPrefix.count))
                                .trimmingCharacters(in: .whitespacesAndNewlines)
                            seedTitle = stripped.isEmpty ? nil : stripped
                        } else if shelf.title.lowercased().hasPrefix(savedPrefix.lowercased()) {
                            let stripped = String(shelf.title.dropFirst(savedPrefix.count))
                                .trimmingCharacters(in: .whitespacesAndNewlines)
                            seedTitle = stripped.isEmpty ? nil : stripped
                        } else {
                            seedTitle = nil
                        }
                    } else {
                        seedTitle = nil
                    }
                    return (
                        idx,
                        TvRow(
                            id: shelf.key,
                            title: localizedTitle,
                            cards: cards,
                            isAnime: false,
                            isRecommendedFromWatched: isFromWatched,
                            recommendationSeedTitle: seedTitle,
                            catalogKind: shelf.contentType,
                            catalogID: shelf.catalogId
                        )
                    )
                }
            }
            var ordered: [(Int, TvRow)] = []
            for await (idx, row) in group {
                if let row { ordered.append((idx, row)) }
            }
            return ordered.sorted { $0.0 < $1.0 }.map(\.1)
        }
    }

    private static func fetchAddonRows(client: PolarClient, catalogs: [AddonCatalogInfo]) async -> [TvRow] {
        await withTaskGroup(of: (Int, TvRow?).self) { group in
            for (idx, cat) in catalogs.enumerated() {
                group.addTask {
                    guard let cards = try? await client.addonCatalog(
                        manifestUrl: cat.manifestUrl,
                        kind: cat.kind,
                        catalogId: cat.catalogId,
                        skip: 0,
                        genre: nil
                    ), !cards.isEmpty else {
                        return (idx, nil)
                    }
                    let title = cat.title.localizedCaseInsensitiveContains(cat.addonName)
                        ? cat.title
                        : "\(cat.title) · \(cat.addonName)"
                    let key = "addon/\(idx)/\(cat.kind)/\(cat.catalogId)"
                    return (idx, TvRow(id: key, title: title, cards: cards))
                }
            }
            var ordered: [(Int, TvRow)] = []
            for await (idx, row) in group {
                if let row { ordered.append((idx, row)) }
            }
            return ordered.sorted { $0.0 < $1.0 }.map(\.1)
        }
    }

    private static func fetchKindFeed(
        client: PolarClient,
        kind: String,
        preferredGenres: [String]
    ) async -> [TvRow] {
        let catalogs = client.discoverCatalogs(kind: kind)
        let availableGenres = Set(client.browseGenres(kind: kind))
        let genres = preferredGenres.filter { availableGenres.contains($0) }
        let addonCatalogs = client.addonCatalogs().filter { $0.kind == kind }

        let catalogRows: [TvRow] = await withTaskGroup(of: (Int, TvRow?).self) { group in
            for (idx, cat) in catalogs.enumerated() {
                group.addTask {
                    guard let cards = try? await client.catalog(
                        kind: kind,
                        id: cat.id,
                        skip: 0,
                        genre: nil
                    ), !cards.isEmpty else {
                        return (idx, nil)
                    }
                    let title = PolarCatalogL10n.catalogTitle(cat)
                    return (
                        idx,
                        TvRow(
                            id: "\(kind)/catalog/\(cat.id)",
                            title: title,
                            cards: cards,
                            isAnime: false,
                            catalogKind: kind,
                            catalogID: cat.id
                        )
                    )
                }
            }
            let offset = catalogs.count
            for (gIdx, genre) in genres.enumerated() {
                group.addTask {
                    guard let cards = try? await client.catalog(
                        kind: kind,
                        id: "popular",
                        skip: 0,
                        genre: genre
                    ), !cards.isEmpty else {
                        return (offset + gIdx, nil)
                    }
                    let localizedGenre = PolarCatalogL10n.genreLabel(genre)
                    let title = kind == "movie"
                        ? PolarL10n.format("apple_player.tvGenreMovies", defaultValue: "%1$@ Movies", localizedGenre)
                        : PolarL10n.format("apple_player.tvGenreShows", defaultValue: "%1$@ Shows", localizedGenre)
                    return (offset + gIdx, TvRow(id: "\(kind)/genre/\(genre)", title: title, cards: cards))
                }
            }
            var ordered: [(Int, TvRow)] = []
            for await (idx, row) in group {
                if let row { ordered.append((idx, row)) }
            }
            return ordered.sorted { $0.0 < $1.0 }.map(\.1)
        }

        let addonRows = await fetchAddonRows(client: client, catalogs: addonCatalogs)
        return (catalogRows + addonRows).filter { !$0.cards.isEmpty }
    }

    // MARK: - Local Library, History, Playlists & Settings

    /// Refreshes Continue Watching, My List, Playlists, Watch History, and settings from `PolarClient`.
    func refreshLocalState() {
        guard let client else { return }
        continueWatching = client.continueWatching()
        let saved = client.library()
        savedLibrary = saved
        savedIDs = Set(saved.map(\.id))
        playlists = client.playlists()
        let history = client.watchHistory()
        watchHistory = history
        refreshSettings()

        let threshold = watchedThresholdFraction
        watchedMetaIDs = Set(
            history.compactMap { entry in
                entry.progressFraction >= threshold ? entry.metaId : nil
            }
        )
    }

    /// Loads `PolarSettingsDocument` from `PolarClient` and syncs runtime `PolarL10n`.
    func refreshSettings() {
        guard let client else { return }
        if let json = try? client.settingsJson() {
            let loaded = PolarSettingsDocument.from(jsonString: json)
            if settings != loaded {
                settings = loaded
            }
            PolarL10n.shared.apply(settingCode: loaded.displayLanguage)
            PolarFont.applyFontPreference(loaded.uiFont)
        }
    }

    /// Updates and persists the profile's interface display language (`""` = System default,
    /// or one of the 25 supported BCP 47 codes), switching runtime localization immediately.
    func setDisplayLanguage(_ code: String) {
        updateSettings { doc in
            doc.displayLanguage = code
        }
        PolarL10n.shared.apply(settingCode: code)
    }

    /// Applies an in-place settings mutation, persists it to `PolarClient`, and syncs if signed in.
    func updateSettings(_ mutate: (inout PolarSettingsDocument) -> Void) {
        var next = settings
        mutate(&next)
        settings = next
        guard let client else { return }
        do {
            let existing = (try? client.settingsJson()) ?? "{}"
            let merged = try next.mergedJSON(into: existing)
            try client.updateSettingsJson(json: merged)
            try? client.flush()
            Task { await syncIfSignedIn() }
        } catch {
            NSLog("polar: settings update not saved: %@", error.localizedDescription)
        }
    }

    /// Refreshes Continue Watching & Watched History after playback.
    func refreshProgress() {
        refreshLocalState()
    }

    func isSaved(_ id: String) -> Bool {
        savedIDs.contains(id)
    }

    func isWatched(_ metaId: String) -> Bool {
        watchedMetaIDs.contains(metaId)
    }

    /// Returns the most recent active or historical resume entry for a title, if any.
    func latestResume(for metaId: String) -> Resume? {
        if let active = continueWatching.first(where: { $0.metaId == metaId }) {
            return active
        }
        return watchHistory.first(where: { $0.metaId == metaId })
    }

    /// Toggles a title in My List and syncs in the background if signed in.
    @discardableResult
    func toggleSaved(card: Card) -> Bool {
        guard let client else { return false }
        let saved = (try? client.toggleLibrary(item: card.asSavedTitle)) ?? isSaved(card.id)
        try? client.flush()
        refreshLocalState()
        Task { await syncIfSignedIn() }
        return saved
    }

    /// Removes a title from Continue Watching.
    func removeFromContinueWatching(metaId: String) {
        guard let client else { return }
        _ = try? client.removeFromContinueWatching(metaId: metaId)
        try? client.flush()
        refreshLocalState()
        Task { await syncIfSignedIn() }
    }

    /// Marks a movie or episode watched and refreshes local progress/history.
    func markWatched(card: Card, episode: Episode? = nil) {
        guard let client else { return }
        let videoId = episode?.id ?? card.id
        let resume = Resume(
            metaId: card.id,
            videoId: videoId,
            kind: card.kind,
            name: card.name,
            poster: card.poster,
            background: card.background,
            season: episode?.season,
            episode: episode?.episode,
            episodeTitle: episode?.title,
            position: 100,
            duration: 100,
            streamJson: "{}",
            updatedAt: UInt64(Date().timeIntervalSince1970 * 1000)
        )
        try? client.markWatched(resume: resume)
        try? client.flush()
        refreshLocalState()
        Task { await syncIfSignedIn() }
    }

    /// Marks a video unwatched and refreshes local progress/history.
    func markUnwatched(videoId: String) {
        guard let client else { return }
        _ = try? client.markUnwatched(videoId: videoId)
        try? client.flush()
        refreshLocalState()
        Task { await syncIfSignedIn() }
    }

    func playlist(id: String) -> PlaylistRecord? {
        playlists.first(where: { $0.id == id })
    }

    @discardableResult
    func addToPlaylist(playlistId: String, card: Card) -> Bool {
        guard let client else { return false }
        let entry = PlaylistEntry(id: card.id, kind: card.kind, name: card.name, poster: card.poster)
        let ok = (try? client.playlistAddItem(id: playlistId, item: entry)) ?? false
        if ok {
            try? client.flush()
            refreshLocalState()
            Task { await syncIfSignedIn() }
        }
        return ok
    }

    @discardableResult
    func removeFromPlaylist(playlistId: String, itemId: String) -> Bool {
        guard let client else { return false }
        let ok = (try? client.playlistRemoveItem(id: playlistId, itemId: itemId)) ?? false
        if ok {
            try? client.flush()
            refreshLocalState()
            Task { await syncIfSignedIn() }
        }
        return ok
    }

    @discardableResult
    func createPlaylist(name: String, firstCard: Card? = nil) -> PlaylistRecord? {
        guard let client else { return nil }
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        let first = firstCard.map { PlaylistEntry(id: $0.id, kind: $0.kind, name: $0.name, poster: $0.poster) }
        guard let created = try? client.playlistCreate(name: trimmed, first: first) else { return nil }
        try? client.flush()
        refreshLocalState()
        Task { await syncIfSignedIn() }
        return created
    }

    @discardableResult
    func deletePlaylist(id: String) -> Bool {
        guard let client else { return false }
        let ok = (try? client.playlistDelete(id: id)) ?? false
        if ok {
            try? client.flush()
            refreshLocalState()
            Task { await syncIfSignedIn() }
        }
        return ok
    }

    // MARK: - Recent Searches

    func addRecentSearch(_ rawQuery: String) {
        let trimmed = rawQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count >= 2 else { return }
        var next = recentSearches.filter { $0.caseInsensitiveCompare(trimmed) != .orderedSame }
        next.insert(trimmed, at: 0)
        if next.count > Self.maxRecentSearches {
            next = Array(next.prefix(Self.maxRecentSearches))
        }
        recentSearches = next
        UserDefaults.standard.set(next, forKey: Self.recentSearchesKey)
    }

    func clearRecentSearches() {
        recentSearches = []
        UserDefaults.standard.removeObject(forKey: Self.recentSearchesKey)
    }

    // MARK: - Lazy Card Metadata, Ratings & Ambient Tint

    func cachedInfo(for card: Card) -> TVEnrichedCardInfo? {
        enrichedMeta[card.id]
    }

    /// Merges any lazily enriched artwork, logo, release info, and rating onto `card`.
    func resolvedCard(for card: Card) -> Card {
        guard let info = enrichedMeta[card.id] else { return card }
        return Card(
            id: card.id,
            kind: card.kind,
            name: info.card.name.isEmpty ? card.name : info.card.name,
            poster: info.card.poster ?? card.poster,
            background: info.card.background ?? card.background,
            logo: info.card.logo ?? card.logo,
            releaseInfo: info.card.releaseInfo ?? card.releaseInfo,
            rating: info.resolvedRating ?? card.rating
        )
    }

    /// Lazily fetches title synopsis, logo, backdrop, genres, season/episode counts, and ratings
    /// when a card is shown in the hero banner or dwells under focus on a rail.
    func enrichCardIfNeeded(_ card: Card) async {
        guard let client else { return }
        if let existing = enrichedMeta[card.id],
           existing.description != nil,
           existing.card.background != nil {
            return
        }
        guard !inFlightEnrich.contains(card.id) else { return }
        inFlightEnrich.insert(card.id)
        defer { inFlightEnrich.remove(card.id) }

        let shouldFetchRatings = settings.ratingsEnabled && card.id.hasPrefix("tt")
        async let fetchedMeta: Title? = try? await client.meta(kind: card.kind, id: card.id)
        async let fetchedRatings: TitleRatings? = shouldFetchRatings
            ? await client.ratings(imdbId: card.id, kind: card.kind)
            : nil

        let meta = await fetchedMeta
        let ratings = await fetchedRatings
        guard !Task.isCancelled else { return }

        let existing = enrichedMeta[card.id]
        let mergedCard = Card(
            id: card.id,
            kind: card.kind,
            name: meta?.card.name ?? existing?.card.name ?? card.name,
            poster: meta?.card.poster ?? existing?.card.poster ?? card.poster,
            background: meta?.card.background ?? existing?.card.background ?? card.background,
            logo: meta?.card.logo ?? existing?.card.logo ?? card.logo,
            releaseInfo: meta?.card.releaseInfo ?? existing?.card.releaseInfo ?? card.releaseInfo,
            rating: ratings?.imdb.map { String(format: "%.1f", $0) }
                ?? meta?.card.rating
                ?? existing?.card.rating
                ?? card.rating
        )

        let regularEpisodes: [Episode] = (meta?.episodes ?? []).filter { $0.season > 0 }
        let regularSeasons: Int? = {
            let nums = Set(regularEpisodes.map(\.season))
            return nums.isEmpty ? nil : nums.count
        }()
        let episodeCount: Int? = meta.flatMap { title -> Int? in
            let count = regularEpisodes.count
            return count > 0 ? count : (title.episodes.isEmpty ? nil : title.episodes.count)
        }
        let seasonRecency = Self.extractSeasonRecency(from: regularEpisodes)

        let info = TVEnrichedCardInfo(
            card: mergedCard,
            description: meta?.description ?? existing?.description,
            genres: (meta?.genres.isEmpty == false ? meta?.genres : existing?.genres) ?? [],
            runtime: meta?.runtime ?? existing?.runtime,
            seasonCount: regularSeasons ?? existing?.seasonCount,
            episodeCount: episodeCount ?? existing?.episodeCount,
            imdbRating: ratings?.imdb.map { String(format: "%.1f", $0) } ?? existing?.imdbRating ?? mergedCard.rating,
            rottenTomatoes: ratings?.rottenTomatoes.map(Int.init) ?? existing?.rottenTomatoes,
            metacritic: ratings?.metacritic.map(Int.init) ?? existing?.metacritic,
            rated: ratings?.rated ?? existing?.rated,
            isAnime: existing?.isAnime ?? false,
            seasonLabel: existing?.seasonLabel,
            airingLabel: existing?.airingLabel,
            latestSeasonNumber: seasonRecency.latestSeasonNumber ?? existing?.latestSeasonNumber,
            latestSeasonPremiereDate: seasonRecency.premiereDate ?? existing?.latestSeasonPremiereDate,
            latestEpisodeAirDate: seasonRecency.latestAirDate ?? existing?.latestEpisodeAirDate
        )
        enrichedMeta[card.id] = info

        if let bg = mergedCard.background, !bg.isEmpty {
            Task.detached(priority: .utility) {
                _ = await ImagePipeline.shared.load(urlString: bg, maxPixelSize: 1280)
            }
        }
        if let logo = mergedCard.logo, !logo.isEmpty {
            Task.detached(priority: .utility) {
                _ = await ImagePipeline.shared.load(urlString: logo, maxPixelSize: 640)
            }
        }
    }

    // MARK: - Real Contextual Badge Signals (#3)

    /// Returns `true` when `card` is a multi-season series with a genuine new season
    /// (latest aired season >= 2 releasing in the current or previous calendar year,
    /// or before enrichment, a multi-year `releaseInfo` span reaching the current/previous year).
    /// Always `false` for movies, single-season series, and older completed shows.
    func hasNewSeason(for card: Card) -> Bool {
        Self.evaluateHasNewSeason(card: resolvedCard(for: card), info: enrichedMeta[card.id])
    }

    /// Returns `true` when `card` is recommended based on something the user watched
    /// (e.g. inside a `"Because you watched …"` / `recommend/…` shelf linked to watch history,
    /// or globally when both `rowTitle` and `rowID` are `nil` and `card` belongs to such a shelf).
    func isRecommendedFromLastWatched(
        _ card: Card,
        inRow rowTitle: String? = nil,
        rowID: String? = nil
    ) -> Bool {
        if let rowID, !rowID.isEmpty {
            if watchedRecommendationRowIDs.contains(rowID) {
                return true
            }
            let lowerID = rowID.lowercased()
            if lowerID.contains("because-watched") || lowerID.contains("because_watched") {
                return true
            }
            if lowerID.hasPrefix("recommend/") {
                let parts = rowID.split(separator: "/")
                if parts.count >= 3 {
                    let seedID = String(parts[2])
                    let watchedSeed = continueWatching.contains(where: { $0.metaId == seedID })
                        || watchHistory.contains(where: { $0.metaId == seedID })
                    if watchedSeed {
                        return true
                    }
                }
            }
        }

        if let rowTitle, !rowTitle.isEmpty {
            let normalizedTitle = rowTitle.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            if normalizedTitle.hasPrefix("because you watched") {
                return true
            }
            let localizedPrefix = L10n.Browse.becauseYouWatched(title: "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
                .lowercased()
            if !localizedPrefix.isEmpty, normalizedTitle.hasPrefix(localizedPrefix) {
                return true
            }
        }

        // If the caller supplied explicit row context and it wasn't a watched-recommendation row,
        // keep the signal scoped to that row instead of bleeding across unrelated shelves.
        if (rowID?.isEmpty == false) || (rowTitle?.isEmpty == false) {
            return false
        }

        return recommendedFromWatchedIDs.contains(card.id)
    }

    /// Returns the watched seed title name (e.g. `"Severance"`) behind a recommendation when known.
    func recommendationSeedTitle(for card: Card, inRowID rowID: String? = nil) -> String? {
        if let rowID, let seed = recommendationSeedByRowID[rowID] {
            return seed
        }
        return recommendationSeedByCardID[card.id]
    }

    /// Returns `(rank: 1...10, categoryLabel)` using localized `L10n` strings (`Movies` / `Shows`)
    /// ONLY when `cardID` actually ranks in the top 10 of Trending Movies or Trending Series.
    func top10Rank(for cardID: String) -> (rank: Int, categoryLabel: String)? {
        let seriesRank = top10SeriesRanks[cardID]
        let movieRank = top10MovieRanks[cardID]
        switch (seriesRank, movieRank) {
        case let (s?, m?):
            return s <= m ? (s, L10n.Nav.shows) : (m, L10n.Nav.movies)
        case let (s?, nil):
            return (s, L10n.Nav.shows)
        case let (nil, m?):
            return (m, L10n.Nav.movies)
        case (nil, nil):
            return nil
        }
    }

    private func rebuildRecommendationIndex(from homeRows: [TvRow]) {
        var rowIDs: Set<String> = []
        var cardIDs: Set<String> = []
        var seedByRow: [String: String] = [:]
        var seedByCard: [String: String] = [:]

        for row in homeRows where row.isRecommendedFromWatched {
            rowIDs.insert(row.id)
            if let seed = row.recommendationSeedTitle, !seed.isEmpty {
                seedByRow[row.id] = seed
            }
            for card in row.cards {
                cardIDs.insert(card.id)
                if let seed = row.recommendationSeedTitle, !seed.isEmpty, seedByCard[card.id] == nil {
                    seedByCard[card.id] = seed
                }
            }
        }

        watchedRecommendationRowIDs = rowIDs
        recommendationSeedByRowID = seedByRow
        recommendationSeedByCardID = seedByCard
        recommendedFromWatchedIDs = cardIDs
    }

    private func updateTop10Indexes(
        homeRows: [TvRow]? = nil,
        showsRows: [TvRow]? = nil,
        moviesRows: [TvRow]? = nil,
        trendingMoviesOverride: [Card]? = nil
    ) {
        if let movieCards = trendingMoviesOverride
            ?? Self.findTrendingCards(kind: "movie", in: moviesRows)
            ?? Self.findTrendingCards(kind: "movie", in: homeRows) {
            top10MovieRanks = Self.buildTop10Map(from: movieCards)
        }
        if let seriesCards = Self.findTrendingCards(kind: "series", in: showsRows)
            ?? Self.findTrendingCards(kind: "series", in: homeRows) {
            top10SeriesRanks = Self.buildTop10Map(from: seriesCards)
        }
    }

    private static func findTrendingCards(kind: String, in rows: [TvRow]?) -> [Card]? {
        guard let rows else { return nil }
        return rows.first(where: { row in
            (row.catalogKind == kind && row.catalogID == "trending")
                || row.id == "catalog/\(kind)/trending"
                || row.id == "\(kind)/catalog/trending"
        })?.cards
    }

    private static func buildTop10Map(from cards: [Card]) -> [String: Int] {
        var ranks: [String: Int] = [:]
        ranks.reserveCapacity(10)
        var rank = 1
        for card in cards {
            guard !card.id.isEmpty, ranks[card.id] == nil else { continue }
            ranks[card.id] = rank
            rank += 1
            if rank > 10 { break }
        }
        return ranks
    }

    nonisolated static func evaluateHasNewSeason(
        card: Card,
        info: TVEnrichedCardInfo?,
        now: Date = Date()
    ) -> Bool {
        guard card.kind == "series" else { return false }
        let calendar = Calendar.current
        let currentYear = calendar.component(.year, from: now)
        let recentFloorYear = currentYear - 1
        let maxFutureDate = now.addingTimeInterval(14 * 86_400)

        var knownMultiSeason = false
        if let info {
            let seasons = max(info.seasonCount ?? 0, info.latestSeasonNumber ?? 0)
            if info.seasonCount != nil || info.latestSeasonNumber != nil {
                guard seasons >= 2 else { return false }
                knownMultiSeason = true
            }
            if let latestAir = info.latestEpisodeAirDate ?? info.latestSeasonPremiereDate {
                let airYear = calendar.component(.year, from: latestAir)
                return airYear >= recentFloorYear && latestAir <= maxFutureDate
            }
        }

        return releaseInfoIndicatesNewSeason(
            info?.card.releaseInfo ?? card.releaseInfo,
            currentYear: currentYear,
            knownMultiSeason: knownMultiSeason
        )
    }

    private nonisolated static func releaseInfoIndicatesNewSeason(
        _ rawReleaseInfo: String?,
        currentYear: Int,
        knownMultiSeason: Bool
    ) -> Bool {
        guard let raw = rawReleaseInfo?.trimmingCharacters(in: .whitespacesAndNewlines),
              !raw.isEmpty else {
            return false
        }
        let recentFloorYear = currentYear - 1
        let years = extractYears(from: raw, maxYear: currentYear + 1)
        guard let firstYear = years.first else { return false }

        if years.count >= 2, let lastYear = years.last {
            return lastYear > firstYear && lastYear >= recentFloorYear && lastYear <= currentYear + 1
        }

        // Open-ended ongoing range like "2022–" or "2022-"
        let hasTrailingRangeDash = raw.contains("–") || raw.contains("-") || raw.contains("—")
        if hasTrailingRangeDash {
            if knownMultiSeason {
                return firstYear < currentYear
            }
            return firstYear <= currentYear - 2
        }
        return false
    }

    private nonisolated static func extractYears(from text: String, maxYear: Int) -> [Int] {
        var years: [Int] = []
        var currentDigits = 0
        var digitCount = 0

        func flush() {
            if digitCount == 4, currentDigits >= 1900, currentDigits <= maxYear {
                years.append(currentDigits)
            }
            currentDigits = 0
            digitCount = 0
        }

        for scalar in text.unicodeScalars {
            if scalar.value >= 0x30 && scalar.value <= 0x39 {
                currentDigits = currentDigits * 10 + Int(scalar.value - 0x30)
                digitCount += 1
            } else {
                flush()
            }
        }
        flush()
        return years
    }

    private nonisolated static func extractSeasonRecency(
        from regularEpisodes: [Episode],
        now: Date = Date()
    ) -> (latestSeasonNumber: Int?, premiereDate: Date?, latestAirDate: Date?) {
        guard !regularEpisodes.isEmpty else { return (nil, nil, nil) }
        let maxFutureDate = now.addingTimeInterval(14 * 86_400)

        var datesBySeason: [UInt32: [Date]] = [:]
        var seasonsWithUnknownDate: Set<UInt32> = []
        for ep in regularEpisodes where ep.season > 0 {
            if let date = parseEpisodeReleaseDate(ep.released) {
                datesBySeason[ep.season, default: []].append(date)
            } else {
                seasonsWithUnknownDate.insert(ep.season)
            }
        }

        // Prefer the highest regular season that has at least one aired (or imminently airing) episode.
        let airedSeasons: [UInt32] = datesBySeason.compactMap { season, dates in
            dates.contains(where: { $0 <= maxFutureDate }) ? season : nil
        }

        if let latestSeason = airedSeasons.max() {
            let validDates = (datesBySeason[latestSeason] ?? []).filter { $0 <= maxFutureDate }
            return (Int(latestSeason), validDates.min(), validDates.max())
        }

        if let fallbackSeason = seasonsWithUnknownDate.max() {
            return (Int(fallbackSeason), nil, nil)
        }
        return (nil, nil, nil)
    }

    /// Pure, Swift-6-`Sendable` parser for `Episode.released` (`YYYY-MM-DD` or ISO-8601 date-time).
    private nonisolated static func parseEpisodeReleaseDate(_ raw: String?) -> Date? {
        guard let raw else { return nil }
        let bytes = Array(raw.trimmingCharacters(in: .whitespacesAndNewlines).utf8)
        guard bytes.count >= 10, bytes[4] == 0x2D, bytes[7] == 0x2D else { return nil }

        func parseInt(_ start: Int, _ length: Int) -> Int? {
            var value = 0
            for i in start..<(start + length) {
                let b = bytes[i]
                guard b >= 0x30 && b <= 0x39 else { return nil }
                value = value * 10 + Int(b - 0x30)
            }
            return value
        }

        guard let year = parseInt(0, 4),
              let month = parseInt(5, 2),
              let day = parseInt(8, 2),
              (1900...2100).contains(year),
              (1...12).contains(month),
              (1...31).contains(day) else {
            return nil
        }

        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
        return calendar.date(from: DateComponents(year: year, month: month, day: day))
    }

    /// Clamps an extracted artwork tint in HSB (`saturation <= 0.55`, `brightness <= 0.45`) per §1.3
    /// so the top-only wash stays calm over pure black.
    static func desaturatedAmbientColor(from tint: ArtTint) -> Color {
        ArtTint.tvClampHSB(red: tint.glowRed, green: tint.glowGreen, blue: tint.glowBlue)
    }

    /// Updates the global ambient backdrop wash from an artwork URL, debounced calmly unless `immediate`.
    func updateAmbientTint(for urlString: String?, immediate: Bool = false) {
        let cleaned = urlString?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let cleaned, !cleaned.isEmpty else {
            ambientTintTask?.cancel()
            lastAmbientURL = nil
            ambientTint = .obsidianFallback
            ambientColor = Self.desaturatedAmbientColor(from: .obsidianFallback)
            return
        }
        if cleaned == lastAmbientURL { return }
        lastAmbientURL = cleaned

        ambientTintTask?.cancel()
        ambientTintTask = Task {
            if !immediate {
                try? await Task.sleep(nanoseconds: TVTheme.dwell)
                guard !Task.isCancelled else { return }
            }
            let extracted = await ArtTintExtractor.shared.tint(for: cleaned) ?? .obsidianFallback
            guard !Task.isCancelled else { return }
            ambientTint = extracted
            ambientColor = Self.desaturatedAmbientColor(from: extracted)
        }
    }

    /// Updates the global ambient backdrop wash for a focused card or hero banner.
    func updateAmbientTint(for card: Card, immediate: Bool = false) {
        let resolved = resolvedCard(for: card)
        updateAmbientTint(for: resolved.background ?? resolved.poster, immediate: immediate)
    }

    // MARK: - Direct Play / Resume Resolution

    /// Resolves the best movie or next-episode `Playing` target for direct play / Play-Pause remote press.
    func resolvePlaying(for card: Card, resumeOverride: Resume? = nil) async -> Playing {
        let resolved = resolvedCard(for: card)
        if let resumeOverride {
            return resumeOverride.playing
        }
        if let active = continueWatching.first(where: { $0.metaId == resolved.id }) {
            return active.playing
        }
        guard let client else {
            return Playing(card: resolved, videoId: resolved.id, episode: nil, resumeAt: 0)
        }
        if resolved.kind == "movie" {
            let target = client.playTargetForMovie(metaId: resolved.id)
            return Playing(
                card: resolved,
                videoId: target.videoId.isEmpty ? resolved.id : target.videoId,
                episode: nil,
                resumeAt: target.resumeAt ?? 0
            )
        }
        if let target = try? await client.playTargetForSeries(metaId: resolved.id) {
            let episode: Episode? = target.season.flatMap { s in
                target.episode.map { e in
                    Episode(
                        id: target.videoId,
                        season: s,
                        episode: e,
                        title: target.episodeTitle ?? "",
                        overview: nil,
                        thumbnail: nil,
                        released: nil
                    )
                }
            }
            return Playing(
                card: resolved,
                videoId: target.videoId.isEmpty ? resolved.id : target.videoId,
                episode: episode,
                resumeAt: target.resumeAt ?? 0
            )
        }
        return Playing(card: resolved, videoId: resolved.id, episode: nil, resumeAt: 0)
    }

    // MARK: - Account Sync & Device Capabilities

    /// Pushes/pulls account changes when signed in and a profile is active.
    func syncIfSignedIn() async {
        guard let client else { return }
        let status = client.accountStatus()
        guard status.configured, status.signedIn, status.activeProfileId != nil else { return }
        if (try? await client.accountSyncNow()) != nil {
            refreshLocalState()
        }
    }

    /// Apple TV device capabilities for `PolarClient.sources(...)` scoring.
    func deviceCapabilities() -> DeviceCapabilities {
        let activeScreen = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first?.screen
        let nativeBounds = activeScreen?.nativeBounds ?? CGRect(x: 0, y: 0, width: 3840, height: 2160)
        let shortSide = min(nativeBounds.width, nativeBounds.height)
        let screenHeight = UInt16(min(max(Int(shortSide.rounded()), 720), 4320))
        return DeviceCapabilities(
            screen: screenHeight,
            preferScreen: true,
            hdr: true,
            dolbyVision: true,
            hevc: VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC),
            av1: VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1),
            form: .tv
        )
    }
}

/// One video to find sources for and play: a movie, or one episode of a show.
struct Playing: Hashable, Identifiable, Sendable {
    let card: Card
    /// The movie's id, or the episode's (`tt…:1:5`): what add-ons are asked for.
    let videoId: String
    let episode: Episode?
    /// Where to start, in seconds (from Continue Watching).
    let resumeAt: Double

    var id: String {
        "\(card.id)|\(videoId)|\(Int(resumeAt))"
    }

    /// The progress entry for this video at `position` of `duration`.
    func resume(position: Double, duration: Double, streamJson: String) -> Resume {
        Resume(
            metaId: card.id,
            videoId: videoId,
            kind: card.kind,
            name: card.name,
            poster: card.poster,
            background: card.background,
            season: episode?.season,
            episode: episode?.episode,
            episodeTitle: episode?.title,
            position: position,
            duration: duration,
            streamJson: streamJson,
            updatedAt: 0
        )
    }
}

extension Resume {
    /// What to play to carry on.
    var playing: Playing {
        let ep = season.flatMap { s in
            episode.map { e in
                Episode(id: videoId, season: s, episode: e, title: episodeTitle ?? "", overview: nil, thumbnail: nil, released: nil)
            }
        }
        return Playing(card: asCard, videoId: videoId, episode: ep, resumeAt: position)
    }

    /// Remaining playback time formatted cleanly for Continue Watching (e.g. `"24m left"` or `"1h 12m left"`).
    var tvRemainingText: String? {
        guard duration > 0, position < duration else { return nil }
        let remainingSec = max(0, duration - position)
        let totalMins = max(1, Int((remainingSec / 60.0).rounded()))
        let durationText: String
        if totalMins >= 60 {
            durationText = L10n.Media.shortRuntimeHoursMinutes(hours: totalMins / 60, minutes: totalMins % 60)
        } else {
            durationText = L10n.Media.shortRuntimeMinutes(minutes: totalMins)
        }
        return PolarL10n.format("apple_player.tvTimeLeft", defaultValue: "%1$@ left", durationText)
    }

    /// Compact episode and remaining-time caption for Continue Watching cards and inline metadata bars.
    var tvProgressCaption: String {
        var parts: [String] = []
        if let season, let episode {
            parts.append(L10n.Media.seasonEpisode(season: Int(season), episode: Int(episode)))
        }
        if let episodeTitle, !episodeTitle.isEmpty {
            parts.append(episodeTitle)
        }
        if let remaining = tvRemainingText {
            parts.append(remaining)
        }
        return parts.joined(separator: " · ")
    }

    /// Plain contextual resume line for `TVHeroBanner`'s bottom-right corner (`S1 · E3 · 24 min left`).
    var tvHeroResumeCaption: String {
        var parts: [String] = []
        if let season, let episode {
            parts.append("S\(season) · E\(episode)")
        }
        if let remaining = tvRemainingText {
            parts.append(remaining)
        }
        return parts.joined(separator: " · ")
    }
}
