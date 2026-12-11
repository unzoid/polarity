import PolarKit
import SwiftUI

private enum PolarRuntimeRegexCache {
    static let hours = try? NSRegularExpression(pattern: #"(\d+)\s*h"#)
    static let minutes = try? NSRegularExpression(pattern: #"(\d+)\s*m"#)
}

/// Parses Stremio/TMDB runtime strings (e.g. `"128 min"`, `"2h 15m"`, `"45"`) into seconds.
func polarParseRuntimeSeconds(_ raw: String?) -> Double? {
    guard let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else { return nil }
    let lower = raw.lowercased()
    var totalMinutes = 0.0
    var matchedUnit = false
    if let hRegex = PolarRuntimeRegexCache.hours,
       let m = hRegex.firstMatch(in: lower, range: NSRange(lower.startIndex..., in: lower)),
       let r = Range(m.range(at: 1), in: lower), let hours = Double(lower[r]) {
        totalMinutes += hours * 60
        matchedUnit = true
    }
    if let mRegex = PolarRuntimeRegexCache.minutes,
       let m = mRegex.firstMatch(in: lower, range: NSRange(lower.startIndex..., in: lower)),
       let r = Range(m.range(at: 1), in: lower), let mins = Double(lower[r]) {
        totalMinutes += mins
        matchedUnit = true
    }
    if matchedUnit {
        return totalMinutes > 0 ? totalMinutes * 60.0 : nil
    }
    let digits = lower.components(separatedBy: CharacterSet.decimalDigits.inverted).joined()
    guard let mins = Double(digits), mins > 0 else { return nil }
    return mins * 60.0
}

/// Shared quick-play helper used by Home, Discover, Anime, and Section Hero cards.
@MainActor
func polarQuickPlayRequest(for card: Card, model: AppModel) async -> SourceSheetRequest? {
    guard let client = model.client else { return nil }
    let viewing = ViewingLimit.active(for: model)
    if viewing.isRestricted {
        let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
            card,
            limit: viewing,
            client: client,
            allowNetworkRatings: true
        )
        guard allowed else { return nil }
    }
    if card.kind == "series", let target = try? await client.playTargetForSeries(metaId: card.id) {
        let meta = try? await client.meta(kind: card.kind, id: card.id)
        let episodes = meta?.episodes ?? []
        let resumeAt = target.resumeAt ?? 0
        let savedDuration = model.continueWatching.first { $0.videoId == target.videoId && $0.duration > 0 }?.duration
        let runtimeSec = savedDuration ?? polarParseRuntimeSeconds(meta?.runtime)
        let code = target.season.flatMap { s in
            target.episode.map { L10n.Media.seasonEpisode(season: Int(s), episode: Int($0)) }
        }
        return SourceSheetRequest(
            card: card,
            videoId: target.videoId,
            subtitle: code.map { c in target.episodeTitle.map { "\(c) · \($0)" } ?? c },
            season: target.season,
            episode: target.episode,
            episodeTitle: target.episodeTitle,
            resumeAt: resumeAt,
            runtimeSec: runtimeSec,
            episodes: episodes,
            autoStart: model.settings.autoPickSource || resumeAt > 0
        )
    } else {
        let metaId = card.id
        let target = await Task.detached(priority: .userInitiated) {
            client.playTargetForMovie(metaId: metaId)
        }.value
        let resumeAt = target.resumeAt ?? 0
        let savedDuration = model.continueWatching.first { $0.metaId == card.id && $0.duration > 0 }?.duration
        let runtimeSec: Double?
        if let savedDuration {
            runtimeSec = savedDuration
        } else {
            let meta = try? await client.meta(kind: card.kind, id: card.id)
            runtimeSec = polarParseRuntimeSeconds(meta?.runtime)
        }
        return SourceSheetRequest(
            card: card,
            videoId: target.videoId,
            resumeAt: resumeAt,
            runtimeSec: runtimeSec,
            autoStart: model.settings.autoPickSource || resumeAt > 0
        )
    }
}

struct HomeView: View {
    enum BrowseFilter: Equatable {
        case all
        case shows
        case movies
        case genre(String, contentType: String?)

        var contentType: String? {
            switch self {
            case .shows: return "series"
            case .movies: return "movie"
            case .all: return nil
            case .genre(_, let type): return type
            }
        }

        var activeGenre: String? {
            if case .genre(let g, _) = self { return g }
            return nil
        }

        var badgeTitle: String? {
            switch self {
            case .all: return nil
            case .shows: return PolarL10n.string("apple_browse.shows", defaultValue: "Shows")
            case .movies: return L10n.Nav.movies
            case .genre(let g, _): return PolarCatalogL10n.genreLabel(g)
            }
        }

        var queryKey: String {
            switch self {
            case .all: return "all"
            case .shows: return "shows"
            case .movies: return "movies"
            case .genre(let g, let type): return "genre:\(type ?? "all"):\(g)"
            }
        }
    }

    @Bindable var model: AppModel
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarToast) private var polarToast
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.polarL10n) private var polarL10n

    @State private var filter: BrowseFilter = .all
    @State private var featured: [Card] = []
    @State private var selectedHeroIndex = 0
    @State private var selectedHeroID: String?
    @State private var isAutoplayAdvancing = false
    @State private var autoplayTargetID: String?
    @State private var isHeroDragging = false
    @State private var isHeroOnScreen = true
    @State private var isHeroScrolledOffScreen = false
    @State private var loadingFeatured = true
    @State private var featuredError: String?
    @State private var loadedFeaturedScopeKey = ""
    @State private var refreshNonce = 0
    @State private var activeTint: ArtTint?
    @State private var showingCategories = false
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingId: String?
    @State private var pageWidth: CGFloat = 393
    @State private var pageHeight: CGFloat = 852
    @Namespace private var chipGlass
    /// Total scroll view top content inset (`safeAreaTop + headerExpandedHeight`) so ambient wash starts behind status bar.
    @State private var topInset: CGFloat = 177
    /// Isolated 120Hz scroll chrome state (wash offset & header backdrop fill) read ONLY by leaf subviews.
    @State private var scrollChrome = BrowseScrollChromeState()
    /// Direction-gated header collapse state (44pt hysteresis).
    @State private var isHeaderCollapsed = false
    @State private var showingNotifications = false
    @State private var openSettingsOnDismiss = false
    /// Viewing-limit-filtered Continue Watching video IDs for restricted profiles.
    @State private var viewingAllowedCWVideoIDs: Set<String> = []
    @State private var viewingCWCacheKey = ""
    /// Cached browse genres loaded outside `body` so scrolling never invokes synchronous FFI.
    @State private var cachedSeriesGenres: [String] = HomeView.fallbackGenres
    @State private var cachedMovieGenres: [String] = HomeView.fallbackGenres
    @State private var cachedMergedGenres: [String] = HomeView.fallbackGenres
    /// Batch-prefetched hero metadata and ratings keyed by card ID for smooth, jump-free presentation.
    @State private var prefetchedHeroMeta: [String: Title] = [:]
    @State private var prefetchedHeroRatings: [String: TitleRatings] = [:]
    @State private var heroPrefetchTask: Task<Void, Never>?
    @State private var siblingTabPrewarmTask: Task<Void, Never>?
    @State private var prewarmedSiblingScopeKey = ""

    /// True on iPad regular-width + regular-height layouts (excludes iPhone Max landscape where `verticalSizeClass == .compact`).
    private var isRegular: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var isPhoneLandscape: Bool {
        !isRegular && (verticalSizeClass == .compact || (pageWidth > pageHeight && pageWidth >= 480))
    }

    private var browseHeaderHeight: CGFloat {
        if isRegular { return 0 }
        return isPhoneLandscape
            ? PolarCollapsingBrowseHeader<EmptyView, EmptyView, EmptyView>.compactLandscapeHeight
            : PolarCollapsingBrowseHeader<EmptyView, EmptyView, EmptyView>.expandedHeight
    }

    private var browseHeaderIndicatorInset: CGFloat {
        if isRegular { return 0 }
        return isPhoneLandscape
            ? PolarCollapsingBrowseHeader<EmptyView, EmptyView, EmptyView>.compactLandscapeHeight
            : PolarCollapsingBrowseHeader<EmptyView, EmptyView, EmptyView>.collapsedHeight
    }

    private var usesBillboardHero: Bool {
        isRegular || isPhoneLandscape
    }

    private var contentGutter: CGFloat {
        isRegular ? 26 : 12
    }

    private var heroHorizontalInset: CGFloat {
        if usesBillboardHero { return isPhoneLandscape ? 16 : 24 }
        return pageWidth < 375 ? 20 : 24
    }

    /// Phone Portrait: `345:498` aspect inset 24/20.
    /// iPad (`.regular`) & Phone Landscape: widescreen `2.353` Billboard (max 60% height, min 330 on iPad;
    /// compact height capped so the hero and next shelf peek comfortably above the tab bar on phone landscape).
    private var heroHeight: CGFloat {
        if usesBillboardHero {
            let width = max(320, pageWidth - heroHorizontalInset * 2)
            let aspectHeight = (width / 2.353).rounded()
            if isRegular {
                let maxBillboard = max(330, (pageHeight * 0.60).rounded())
                return min(max(330, aspectHeight), maxBillboard)
            } else {
                // Compact phone landscape: fit comfortably below single-row 54pt header & above tab bar.
                let compactCap = min(228, max(176, (pageHeight - 104).rounded()))
                return min(max(176, aspectHeight), compactCap)
            }
        }
        let width = max(240, min(pageWidth, 560) - heroHorizontalInset * 2)
        let portraitHeight = max(300, (width * 498.0 / 345.0).rounded())
        return min(portraitHeight, max(280, (pageHeight * 0.72).rounded()))
    }

    private var heroCornerRadius: CGFloat {
        usesBillboardHero ? PolarRadii.billboard : PolarRadii.heroCard
    }

    private var heroWashReach: CGFloat {
        max((pageHeight * 0.78).rounded(), heroHeight + topInset + 96)
    }

    private var continueWatchingCardWidth: CGFloat {
        if isRegular {
            let available = pageWidth - contentGutter * 2 - 32
            return min(332, max(254, (available / 3.0).rounded()))
        }
        return min(276, max(254, pageWidth - 56))
    }

    private static let fallbackGenres = [
        "Action", "Adventure", "Animation", "Comedy", "Crime",
        "Documentary", "Drama", "Fantasy", "Horror", "Mystery",
        "Romance", "Sci-Fi", "Thriller",
    ]

    private var availableGenres: [String] {
        switch filter.contentType {
        case "series":
            return cachedSeriesGenres
        case "movie":
            return cachedMovieGenres
        default:
            return cachedMergedGenres
        }
    }

    private func refreshCachedGenres() async {
        guard let client = model.client else {
            cachedSeriesGenres = Self.fallbackGenres
            cachedMovieGenres = Self.fallbackGenres
            cachedMergedGenres = Self.fallbackGenres
            return
        }
        let result = await Task.detached(priority: .userInitiated) {
            let series = client.browseGenres(kind: "series")
            let movies = client.browseGenres(kind: "movie")
            return (series, movies)
        }.value
        guard !Task.isCancelled else { return }
        let seriesList = result.0.isEmpty ? Self.fallbackGenres : result.0
        let movieList = result.1.isEmpty ? Self.fallbackGenres : result.1
        var seen = Set<String>()
        let merged = (result.0 + result.1)
            .filter { seen.insert($0).inserted }
            .sorted {
                PolarCatalogL10n.genreLabel($0)
                    .localizedCaseInsensitiveCompare(PolarCatalogL10n.genreLabel($1)) == .orderedAscending
            }
        cachedSeriesGenres = seriesList
        cachedMovieGenres = movieList
        cachedMergedGenres = merged.isEmpty ? Self.fallbackGenres : merged
    }

    private var featuredScopeKey: String {
        "\(BrowseSessionScope.browseScopeKey(model: model))|\(filter.queryKey)"
    }

    private var displayedFeatured: [Card] {
        guard loadedFeaturedScopeKey == featuredScopeKey else { return [] }
        switch filter {
        case .all:
            return featured
        case .shows:
            return featured.filter { $0.kind == "series" }
        case .movies:
            return featured.filter { $0.kind == "movie" }
        case .genre(_, let type):
            if let type {
                return featured.filter { $0.kind == type }
            }
            return featured
        }
    }

    private var currentHeroCard: Card? {
        let list = displayedFeatured
        guard !list.isEmpty else { return nil }
        if let selectedHeroID, let match = list.first(where: { $0.id == selectedHeroID }) {
            return match
        }
        return list[min(selectedHeroIndex, list.count - 1)]
    }

    /// Mobile rhythm: predominantly crisp vertical poster shelves; cap horizontal landscape shelves to at most 1.
    private var displayedShelves: [Shelf] {
        let raw: [Shelf]
        switch filter {
        case .all:
            raw = model.shelves
        case .shows:
            let own = model.shelves.filter { $0.contentType == "series" }
            raw = own + typeExtraShelves(kind: "series", existing: own)
        case .movies:
            let own = model.shelves.filter { $0.contentType == "movie" }
            raw = own + typeExtraShelves(kind: "movie", existing: own)
        case .genre(let genre, let onlyType):
            let kinds: [String] = onlyType.map { [$0] } ?? ["series", "movie"]
            var shelves: [Shelf] = []
            for kind in kinds {
                let label = kind == "movie" ? "Movies" : "Shows"
                shelves.append(Shelf(key: "genre:\(kind):popular:\(genre)", kind: .catalog, contentType: kind, catalogId: "popular", genre: genre, seedId: nil, title: "Popular \(genre) \(label)", shape: .poster))
            }
            for kind in kinds {
                let label = kind == "movie" ? "Movies" : "Shows"
                shelves.append(Shelf(key: "genre:\(kind):new:\(genre)", kind: .catalog, contentType: kind, catalogId: "new", genre: genre, seedId: nil, title: "New \(genre) \(label)", shape: .poster))
            }
            for kind in kinds {
                let label = kind == "movie" ? "Movies" : "Shows"
                shelves.append(Shelf(key: "genre:\(kind):top:\(genre)", kind: .catalog, contentType: kind, catalogId: "top_rated", genre: genre, seedId: nil, title: "Critically Acclaimed \(genre) \(label)", shape: .poster))
            }
            return shelves
        }

        // Keep at most 1 landscape shelf on Home (preferring the first "Because you watched…" shelf) so Home stays crisp & vertical.
        var usedLandscape = false
        return raw.map { shelf in
            guard shelf.shape == .landscape else { return shelf }
            if !usedLandscape && shelf.kind == .because {
                usedLandscape = true
                return shelf
            }
            return Shelf(
                key: shelf.key,
                kind: shelf.kind,
                contentType: shelf.contentType,
                catalogId: shelf.catalogId,
                genre: shelf.genre,
                seedId: shelf.seedId,
                title: shelf.title,
                shape: .poster
            )
        }
    }

    private func typeExtraShelves(kind: String, existing: [Shelf]) -> [Shelf] {
        let label = kind == "movie" ? "Movies" : "Shows"
        let existingKeys = Set(existing.map { "\($0.contentType)|\($0.catalogId)|\($0.genre ?? "")" })
        let genres = kind == "movie" ? cachedMovieGenres : cachedSeriesGenres
        return genres.compactMap { genre -> Shelf? in
            let sig = "\(kind)|popular|\(genre)"
            guard !existingKeys.contains(sig) else { return nil }
            return Shelf(
                key: "extra:\(kind):popular:\(genre)",
                kind: .catalog,
                contentType: kind,
                catalogId: "popular",
                genre: genre,
                seedId: nil,
                title: "\(genre) \(label)",
                shape: .poster
            )
        }
    }

    private var hasActiveDownloads: Bool {
        model.downloads.contains { $0.state == .downloading }
    }

    private var rawContinueWatchingForFilter: [Resume] {
        switch filter {
        case .all:
            return model.continueWatching
        case .shows:
            return model.continueWatching.filter { $0.kind == "series" }
        case .movies:
            return model.continueWatching.filter { $0.kind == "movie" }
        case .genre:
            return []
        }
    }

    private func continueWatchingViewingKey(items: [Resume], viewing: ViewingLimit) -> String {
        let ids = items.map(\.videoId).joined(separator: ",")
        return "\(viewing.cacheKey)|\(model.accountStatus.activeProfileId ?? "")|\(ids)"
    }

    /// Continue Watching filtered by active browse filter AND active profile `ViewingLimit` (#12 P0.3).
    private var filteredContinueWatching: [Resume] {
        let base = rawContinueWatchingForFilter
        let viewing = ViewingLimit.active(for: model)
        guard viewing.isRestricted else { return base }

        let key = continueWatchingViewingKey(items: model.continueWatching, viewing: viewing)
        if viewingCWCacheKey == key {
            return base.filter { viewingAllowedCWVideoIDs.contains($0.videoId) }
        }
        // Fast synchronous fallback using already-cached certifications so restricted titles never flash.
        return base.filter { item in
            if item.metaId.hasPrefix("local:") { return true }
            guard let cached = ViewingLimitCertificationResolver.shared.cachedCertification(for: item.metaId) else {
                return false
            }
            return viewing.isAllowed(certification: cached)
        }
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: isRegular ? 24 : 16) {
                if isRegular {
                    regularBrowseHeaderRow
                }

                if model.accountStatus.hasUnopenedSecrets {
                    lockedSecretsBanner
                        .padding(.horizontal, contentGutter)
                }

                heroSection

                if model.settings.showContinueWatching, !filteredContinueWatching.isEmpty {
                    continueWatchingSection
                }

                ForEach(Array(displayedShelves.enumerated()), id: \.element.key) { shelfIndex, shelf in
                    HomeShelfRow(
                        shelf: shelf,
                        model: model,
                        refreshNonce: refreshNonce,
                        staggerOffset: 3 + shelfIndex * 6,
                        onQuickPlay: { card in
                            Task { await quickPlay(card) }
                        }
                    )
                }
            }
            .padding(.top, isRegular ? 6 : (isPhoneLandscape ? 8 : 10))
            .padding(.bottom, PolarSpacing.xl)
            .background(alignment: .top) {
                BrowseHeaderScrollOffsetProbe()
            }
        }
        .polarImmediateScrollTouches()
        .contentMargins(.top, browseHeaderHeight, for: .scrollContent)
        .contentMargins(.top, browseHeaderIndicatorInset, for: .scrollIndicators)
        .modifier(SoftTopScrollEdgeModifier())
        .scrollContentBackground(.hidden)
        .background(alignment: .top) {
            // Full-bleed top-right radial art-tint wash spanning edge-to-edge behind status bar & landscape safe areas.
            ArtTintWashBackdrop(
                scrollChrome: scrollChrome,
                tint: activeTint,
                reach: heroWashReach,
                overscroll: 240
            )
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size in
            pageWidth = size.width
            pageHeight = size.height
        }
        .modifier(BrowseHeaderScrollTracker(
            scrollChrome: scrollChrome,
            isCollapsed: $isHeaderCollapsed,
            contentTopInset: $topInset,
            headerExpandedHeight: browseHeaderHeight,
            disableCollapse: isRegular || isPhoneLandscape,
            onScrollYChange: { scrollY in
                let clampedWash = max(-240, min(heroWashReach + 64, scrollY))
                if abs(clampedWash - scrollChrome.washScrollY) > 0.5 {
                    scrollChrome.washScrollY = clampedWash
                }
                let offScreen = scrollY > heroHeight * 0.85
                if offScreen != isHeroScrolledOffScreen {
                    isHeroScrolledOffScreen = offScreen
                }
            }
        ))
        .overlay(alignment: .top) {
            if !isRegular {
                let unreadCount = model.unreadNotificationCount
                PolarCollapsingBrowseHeader(
                    isCollapsed: isHeaderCollapsed,
                    scrollChrome: scrollChrome,
                    tint: activeTint,
                    singleRow: isPhoneLandscape,
                    leading: {
                        PolarWordmark(height: isPhoneLandscape ? 21 : 24, sectionTitle: filter.badgeTitle)
                            .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick, value: filter.badgeTitle)
                    },
                    trailing: {
                        HStack(spacing: isPhoneLandscape ? 2 : 4) {
                            BrowseHeaderIconButton(icon: "arrow.down.to.line", label: L10n.Nav.downloads, badge: hasActiveDownloads) {
                                model.pendingLibrarySection = "Downloads"
                                model.selectedTab = .library
                            }
                            BrowseHeaderIconButton(
                                icon: "bell",
                                label: unreadCount > 0
                                    ? PolarL10n.format(
                                        "apple_browse.a11yNotificationsUnread",
                                        defaultValue: "Notifications, %1$lld unread",
                                        Int64(unreadCount)
                                    )
                                    : L10n.Nav.notifications,
                                badge: unreadCount > 0
                            ) {
                                showingNotifications = true
                            }
                            BrowseHeaderProfileButton(model: model, inToolbar: false)
                        }
                    },
                    pills: {
                        browseChipsBar(horizontalPadding: isPhoneLandscape ? 4 : 12)
                    }
                )
            }
        }
        .navigationTitle("")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(isRegular ? .visible : .hidden, for: .navigationBar)
        .toolbar {
            if isRegular {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    let unreadCount = model.unreadNotificationCount
                    BrowseHeaderIconButton(
                        icon: "arrow.down.to.line",
                        label: L10n.Nav.downloads,
                        badge: hasActiveDownloads,
                        inToolbar: true
                    ) {
                        model.pendingLibrarySection = "Downloads"
                        model.selectedTab = .library
                    }
                    BrowseHeaderIconButton(
                        icon: "bell",
                        label: unreadCount > 0
                            ? PolarL10n.format(
                                "apple_browse.a11yNotificationsUnread",
                                defaultValue: "Notifications, %1$lld unread",
                                Int64(unreadCount)
                            )
                            : L10n.Nav.notifications,
                        badge: unreadCount > 0,
                        inToolbar: true
                    ) {
                        showingNotifications = true
                    }
                    BrowseHeaderProfileButton(model: model, inToolbar: true)
                }
            }
        }
        .sheet(isPresented: $showingNotifications, onDismiss: {
            if openSettingsOnDismiss {
                openSettingsOnDismiss = false
                model.showingSettings = true
            }
        }) {
            NotificationsSheetView(model: model) {
                openSettingsOnDismiss = true
            }
            .polarityPreferences(model.settings)
            .environment(\.polarToast, polarToast)
            .presentationDetents([.large])
            .presentationDragIndicator(.visible)
            .presentationBackground(PolarColors.sheet)
            .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .refreshable {
            BrowseHeroSessionCache.clear()
            BrowseShelfSessionCache.clear()
            prewarmedSiblingScopeKey = ""
            refreshNonce += 1
            await model.syncNow()
            model.reloadLocalState()
            async let featuredTask: Void = loadFeatured(forceRefresh: true)
            async let inboxTask: Void = model.refreshNotificationInbox()
            _ = await (featuredTask, inboxTask)
        }
        .onReceive(NotificationCenter.default.publisher(for: AppModel.didClearAllCachesNotification)) { _ in
            heroPrefetchTask?.cancel()
            siblingTabPrewarmTask?.cancel()
            prefetchedHeroMeta = [:]
            prefetchedHeroRatings = [:]
            prewarmedSiblingScopeKey = ""
            refreshNonce += 1
            Task { await loadFeatured(forceRefresh: true) }
        }
        .onChange(of: model.pendingHomeFilter, initial: true) { _, start in
            guard let start else { return }
            filter = start == "series" ? .shows : .movies
            model.pendingHomeFilter = nil
        }
        .onChange(of: displayedFeatured.map(\.id)) { _, _ in
            syncHeroSelection(to: displayedFeatured)
        }
        .task(id: "\(model.client != nil)|\(model.indexSource)|\(model.settings.language)|\(model.accountStatus.activeProfileId ?? "")|\(model.addonsRevision)|\(polarL10n.activeCode)") {
            await refreshCachedGenres()
        }
        .task(id: "\(model.accountStatus.activeProfileId ?? "")|\(model.library.count)|\(model.downloads.count)") {
            await model.refreshNotificationInbox()
        }
        .task(id: continueWatchingViewingKey(items: model.continueWatching, viewing: ViewingLimit.active(for: model))) {
            let viewing = ViewingLimit.active(for: model)
            let snapshot = model.continueWatching
            let key = continueWatchingViewingKey(items: snapshot, viewing: viewing)
            let cwURLs = snapshot.prefix(8).compactMap { $0.background ?? $0.poster }
            if !cwURLs.isEmpty {
                await ImagePipeline.shared.prefetch(urls: cwURLs, maxPixelSize: 640)
            }
            guard viewing.isRestricted else {
                viewingAllowedCWVideoIDs = Set(snapshot.map(\.videoId))
                viewingCWCacheKey = key
                return
            }
            let nonLocalCards = snapshot.filter { !$0.metaId.hasPrefix("local:") }.map(\.asCard)
            let allowedCards = await ViewingLimitCertificationResolver.shared.filterCards(
                nonLocalCards,
                limit: viewing,
                client: model.client
            )
            guard !Task.isCancelled else { return }
            let allowedMetaIDs = Set(allowedCards.map(\.id))
            viewingAllowedCWVideoIDs = Set(
                snapshot.compactMap { item in
                    (item.metaId.hasPrefix("local:") || allowedMetaIDs.contains(item.metaId)) ? item.videoId : nil
                }
            )
            viewingCWCacheKey = key
        }
        .task(id: "\(model.client != nil)|\(featuredScopeKey)") {
            await loadFeatured()
        }
        .task(id: "\(currentHeroCard?.id ?? "")|\(featuredScopeKey)|\(refreshNonce)") {
            guard let card = currentHeroCard else {
                activeTint = nil
                return
            }
            let cardId = card.id
            let artURL = card.background ?? card.poster
            async let tintTask: ArtTint? = ArtTintExtractor.shared.tint(for: artURL)
            if let logoURL = card.logo, !logoURL.isEmpty {
                _ = await ImagePipeline.shared.load(urlString: logoURL, maxPixelSize: 640)
            }
            if let extracted = await tintTask {
                guard !Task.isCancelled, currentHeroCard?.id == cardId else { return }
                withAnimation(reduceMotion ? PolarMotion.reduced : .easeInOut(duration: 0.9)) {
                    activeTint = extracted
                }
            }
            guard !Task.isCancelled else { return }
            let list = displayedFeatured
            if list.count > 1 {
                let nextIndex = (selectedHeroIndex + 1) % list.count
                let nextCard = list[nextIndex]
                if let nextURL = nextCard.background ?? nextCard.poster {
                    let prefetchPixels: Int = usesBillboardHero ? 1600 : 1200
                    _ = await ImagePipeline.shared.load(urlString: nextURL, maxPixelSize: prefetchPixels)
                }
                if let nextLogo = nextCard.logo, !nextLogo.isEmpty {
                    _ = await ImagePipeline.shared.load(urlString: nextLogo, maxPixelSize: 640)
                }
            }
        }
        .fullScreenCover(isPresented: $showingCategories) {
            CategoriesGlassOverlay(
                title: filter.contentType == "series"
                    ? PolarL10n.string("apple_browse.showCategories", defaultValue: "Show Categories")
                    : filter.contentType == "movie"
                        ? PolarL10n.string("apple_browse.movieCategories", defaultValue: "Movie Categories")
                        : PolarL10n.string("apple_browse.categories", defaultValue: "Categories"),
                genres: availableGenres,
                selected: filter.activeGenre,
                onPick: { genre in
                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui) {
                        if let genre {
                            filter = .genre(genre, contentType: filter.contentType)
                        } else if let scopedType = filter.contentType {
                            filter = scopedType == "series" ? .shows : .movies
                        } else {
                            filter = .all
                        }
                        showingCategories = false
                    }
                },
                onClose: {
                    showingCategories = false
                }
            )
            .polarityPreferences(model.settings)
            .preferredColorScheme(model.settings.resolvedColorScheme)
            .presentationBackground(.clear)
        }
        .fullScreenCover(item: $quickPlayRequest, onDismiss: {
            if openSettingsAfterSourcesDismiss {
                openSettingsAfterSourcesDismiss = false
                model.showingSettings = true
            }
        }) { request in
            SourcesOverlayView(
                request: request,
                model: model,
                onRequestSettings: { openSettingsAfterSourcesDismiss = true }
            )
            .polarityPreferences(model.settings)
            .environment(\.polarToast, polarToast)
        }
    }

    // MARK: iPad Regular In-Scroll Header Row (Harmonious with iPadOS .sidebarAdaptable)

    private var regularBrowseHeaderRow: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: 16) {
                PolarWordmark(height: 28, sectionTitle: filter.badgeTitle)
                    .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick, value: filter.badgeTitle)
                Spacer(minLength: 12)
                browseChipsBar(horizontalPadding: 0)
            }

            VStack(alignment: .leading, spacing: 10) {
                PolarWordmark(height: 28, sectionTitle: filter.badgeTitle)
                    .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick, value: filter.badgeTitle)
                browseChipsBar(horizontalPadding: 0)
            }
        }
        .padding(.horizontal, contentGutter)
    }

    // MARK: Browse Filter Chips (Shows · Movies · Categories ▾)

    private func browseChipsBar(horizontalPadding: CGFloat) -> some View {
        let activeGenre = filter.activeGenre
        let scopedKind = filter.contentType
        return ScrollView(.horizontal, showsIndicators: false) {
            PolarGlassChipGroup {
                if filter != .all {
                    PolarGlassChip(active: false, square: true, glassID: ("clear", chipGlass), action: {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) { filter = .all }
                    }) {
                        Image(systemName: "xmark")
                            .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                    }
                    .accessibilityLabel(PolarL10n.string("apple_browse.clearFilter", defaultValue: "Clear filter"))
                }

                if filter == .all || scopedKind == "series" {
                    PolarGlassChip(active: scopedKind == "series", glassID: ("shows", chipGlass), action: {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            switch filter {
                            case .shows:
                                filter = .all
                            case .genre(_, let type) where type == "series":
                                filter = .shows
                            default:
                                filter = .shows
                            }
                        }
                    }) {
                        Text(PolarL10n.string("apple_browse.shows", defaultValue: "Shows"))
                    }
                }

                if filter == .all || scopedKind == "movie" {
                    PolarGlassChip(active: scopedKind == "movie", glassID: ("movies", chipGlass), action: {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            switch filter {
                            case .movies:
                                filter = .all
                            case .genre(_, let type) where type == "movie":
                                filter = .movies
                            default:
                                filter = .movies
                            }
                        }
                    }) {
                        Text(L10n.Nav.movies)
                    }
                }

                PolarGlassChip(active: activeGenre != nil, glassID: ("categories", chipGlass), action: {
                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick) { showingCategories = true }
                }) {
                    Text(
                        activeGenre.map(PolarCatalogL10n.genreLabel)
                            ?? PolarL10n.string("apple_browse.categories", defaultValue: "Categories")
                    )
                        .contentTransition(.interpolate)
                    Image(systemName: "chevron.down")
                        .font(.polar(11, weight: .bold, relativeTo: .caption2))
                }
            }
            .fixedSize(horizontal: true, vertical: false)
            .padding(.horizontal, horizontalPadding)
            .padding(.vertical, 4)
        }
        .scrollClipDisabled(!isPhoneLandscape)
        .polarImmediateScrollTouches()
        .id(polarL10n.layoutDirection)
        .sensoryFeedback(.selection, trigger: filter)
    }

    private var lockedSecretsBanner: some View {
        Button {
            model.showingSettings = true
        } label: {
            PolarNoticeCard(
                icon: "lock.trianglebadge.exclamationmark.fill",
                title: PolarL10n.string("apple_browse.syncLockedTitle", defaultValue: "Account Sync Locked"),
                message: PolarL10n.string(
                    "apple_browse.syncLockedMessage",
                    defaultValue: "Enter your passphrase in Settings → Account to unlock your synced add-ons and keys."
                ),
                tint: PolarColors.warning
            ) {
                Image(systemName: "chevron.forward")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
                    .padding(.top, 2)
            }
        }
        .buttonStyle(PolarCardPressStyle())
    }

    // MARK: Hero / Billboard Stage (Zero Carousel Dots, 8s Autoplay Paused on Drag / Off-Screen / Reduce Motion)

    /// Autoplay conditions safe to observe in `HomeView.body`.
    /// Deliberately excludes `drawer?.isPresented` so opening/closing the Title Drawer never invalidates
    /// `HomeView.body` and all its shelves; drawer presentation is checked inside the autoplay loop instead.
    private var heroAutoplayBaseAllowed: Bool {
        model.settings.heroAutoplay
            && !reduceMotion
            && scenePhase == .active
            && model.selectedTab == .home
            && isHeroOnScreen
            && !isHeroScrolledOffScreen
            && !isHeroDragging
            && !showingCategories
            && !showingNotifications
            && !model.showingSettings
            && !model.showingProfileSwitcher
            && !model.showingWatchParty
            && !model.showingSignIn
            && quickPlayRequest == nil
    }

    private func heroAutoplayKey(count: Int) -> String {
        "\(heroAutoplayBaseAllowed)|\(count)|\(selectedHeroIndex)"
    }

    private func syncHeroSelection(to items: [Card]) {
        guard !items.isEmpty else {
            selectedHeroID = nil
            selectedHeroIndex = 0
            return
        }
        if let currentID = selectedHeroID,
           let idx = items.firstIndex(where: { $0.id == currentID }) {
            selectedHeroIndex = idx
        } else {
            selectedHeroIndex = 0
            selectedHeroID = items[0].id
        }
    }

    @ViewBuilder
    private var heroSection: some View {
        let scopeMatches = loadedFeaturedScopeKey == featuredScopeKey
        let items = displayedFeatured
        let effectiveLoading = scopeMatches ? loadingFeatured : true
        let effectiveError = scopeMatches ? featuredError : nil
        let heroCardWidth = max(240, pageWidth - heroHorizontalInset * 2)
        let shadowBleed: CGFloat = 14

        ZStack {
            if !items.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(spacing: 0) {
                        ForEach(items, id: \.id) { card in
                            NetflixHeroCard(
                                card: card,
                                model: model,
                                genreTag: filter.activeGenre,
                                isResumable: model.continueWatchingMetaIDs.contains(card.id),
                                isQuickPlaying: quickPlayingId == card.id,
                                layout: usesBillboardHero ? .billboard : .portrait,
                                heroWidth: heroCardWidth,
                                prefetchedMeta: prefetchedHeroMeta[card.id],
                                prefetchedRatings: prefetchedHeroRatings[card.id],
                                refreshNonce: refreshNonce,
                                onQuickPlay: {
                                    Task { await quickPlay(card) }
                                }
                            )
                            .frame(height: heroHeight)
                            .padding(.horizontal, heroHorizontalInset)
                            .padding(.bottom, shadowBleed)
                            .frame(width: max(280, pageWidth))
                            .id(card.id)
                        }
                    }
                    .scrollTargetLayout()
                }
                .polarImmediateScrollTouches()
                .scrollTargetBehavior(.viewAligned(limitBehavior: .always))
                .scrollPosition(id: $selectedHeroID)
                .frame(width: max(280, pageWidth), height: heroHeight + shadowBleed)
                .padding(.bottom, -shadowBleed)
                .id(polarL10n.layoutDirection)
                .modifier(HeroScrollPhaseTracker(isDragging: $isHeroDragging))
                .onAppear {
                    isHeroOnScreen = true
                    syncHeroSelection(to: items)
                }
                .onDisappear {
                    isHeroOnScreen = false
                    isAutoplayAdvancing = false
                    autoplayTargetID = nil
                }
                .onChange(of: isHeroDragging) { _, dragging in
                    if dragging {
                        isAutoplayAdvancing = false
                        autoplayTargetID = nil
                    }
                }
                .onChange(of: isHeroScrolledOffScreen) { _, offScreen in
                    if offScreen {
                        isAutoplayAdvancing = false
                        autoplayTargetID = nil
                    }
                }
                .onChange(of: selectedHeroID) { oldID, newID in
                    guard let newID,
                          let idx = displayedFeatured.firstIndex(where: { $0.id == newID }) else { return }
                    if selectedHeroIndex != idx {
                        selectedHeroIndex = idx
                    }
                    let matchedAutoplay = isAutoplayAdvancing && (autoplayTargetID == nil || autoplayTargetID == newID)
                    isAutoplayAdvancing = false
                    autoplayTargetID = nil
                    if !matchedAutoplay, oldID != nil, oldID != newID {
                        PolarHaptics.impact(.soft)
                    }
                }
                .accessibilityAdjustableAction { direction in
                    guard items.count > 1 else { return }
                    let nextIdx: Int
                    switch direction {
                    case .increment:
                        nextIdx = (selectedHeroIndex + 1) % items.count
                    case .decrement:
                        nextIdx = (selectedHeroIndex - 1 + items.count) % items.count
                    @unknown default:
                        return
                    }
                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui) {
                        selectedHeroIndex = nextIdx
                        selectedHeroID = items[nextIdx].id
                    }
                }
                .task(id: heroAutoplayKey(count: items.count)) {
                    guard heroAutoplayBaseAllowed, items.count > 1 else {
                        isAutoplayAdvancing = false
                        autoplayTargetID = nil
                        return
                    }
                    while !Task.isCancelled {
                        try? await Task.sleep(for: .seconds(8))
                        guard !Task.isCancelled, heroAutoplayBaseAllowed else {
                            isAutoplayAdvancing = false
                            autoplayTargetID = nil
                            return
                        }
                        if drawer?.isPresented == true {
                            while !Task.isCancelled && drawer?.isPresented == true {
                                try? await Task.sleep(for: .seconds(1))
                            }
                            continue
                        }
                        let currentItems = displayedFeatured
                        guard currentItems.count > 1 else {
                            isAutoplayAdvancing = false
                            autoplayTargetID = nil
                            return
                        }
                        let nextIdx = (selectedHeroIndex + 1) % currentItems.count
                        let nextID = currentItems[nextIdx].id
                        autoplayTargetID = nextID
                        isAutoplayAdvancing = true
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.heroArt) {
                            selectedHeroIndex = nextIdx
                            selectedHeroID = nextID
                        }
                    }
                }
                .transition(.opacity)
            } else if effectiveLoading {
                BrowseHeroSkeleton(isBillboard: usesBillboardHero, height: heroHeight)
                    .padding(.horizontal, heroHorizontalInset)
                    .transition(.opacity)
            } else if let effectiveError {
                PolarErrorState(
                    title: PolarL10n.string("apple_browse.loadFeaturedFailed", defaultValue: "Couldn't Load Featured Titles"),
                    message: effectiveError,
                    icon: "wifi.exclamationmark",
                    isRetrying: effectiveLoading,
                    onRetry: {
                        Task { await loadFeatured() }
                    }
                )
                .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: heroCornerRadius, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: heroCornerRadius, style: .continuous)
                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                )
                .padding(.horizontal, heroHorizontalInset)
                .transition(.opacity)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: items.isEmpty)
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: effectiveLoading)
    }

    // MARK: Continue Watching Section

    private var continueWatchingSection: some View {
        let items = filteredContinueWatching
        let cardWidth = continueWatchingCardWidth
        return VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(L10n.Browse.continueWatching)
                .padding(.horizontal, contentGutter)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(spacing: isRegular ? 16 : 12) {
                    ForEach(items, id: \.videoId) { item in
                        ContinueWatchingCard(
                            item: item,
                            model: model,
                            cardWidth: cardWidth,
                            isLaunching: quickPlayingId == item.videoId,
                            onResume: {
                                Task { await quickPlayResume(item) }
                            }
                        )
                    }
                }
                .padding(.horizontal, contentGutter)
            }
            .polarImmediateScrollTouches()
            .id(polarL10n.layoutDirection)
        }
    }

    private func quickPlayResume(_ item: Resume) async {
        guard quickPlayingId == nil else { return }
        quickPlayingId = item.videoId
        defer { quickPlayingId = nil }

        let viewing = ViewingLimit.active(for: model)
        if viewing.isRestricted {
            let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
                item.asCard,
                limit: viewing,
                client: model.client,
                allowNetworkRatings: true
            )
            guard allowed else { return }
        }

        let meta: Title?
        if item.kind == "series" || item.duration <= 0, let client = model.client {
            meta = try? await client.meta(kind: item.kind, id: item.metaId)
        } else {
            meta = nil
        }
        let episodes = item.kind == "series" ? (meta?.episodes ?? []) : []
        let runtimeSec = item.duration > 0 ? item.duration : polarParseRuntimeSeconds(meta?.runtime)
        let code = item.season.flatMap { s in
            item.episode.map { L10n.Media.seasonEpisode(season: Int(s), episode: Int($0)) }
        }
        quickPlayRequest = SourceSheetRequest(
            card: item.asCard,
            videoId: item.videoId,
            subtitle: code.map { c in item.episodeTitle.map { "\(c) · \($0)" } ?? c },
            season: item.season,
            episode: item.episode,
            episodeTitle: item.episodeTitle,
            resumeAt: item.position,
            runtimeSec: runtimeSec,
            episodes: episodes,
            autoStart: true
        )
    }

    private func quickPlay(_ card: Card) async {
        guard quickPlayingId == nil else { return }
        quickPlayingId = card.id
        defer { quickPlayingId = nil }
        quickPlayRequest = await polarQuickPlayRequest(for: card, model: model)
    }

    private func loadFeatured(forceRefresh: Bool = false) async {
        let scopeKey = featuredScopeKey
        let scopeChanged = loadedFeaturedScopeKey != scopeKey
        if scopeChanged {
            heroPrefetchTask?.cancel()
            featured = []
            selectedHeroIndex = 0
            selectedHeroID = nil
            activeTint = nil
            prefetchedHeroMeta = [:]
            prefetchedHeroRatings = [:]
            featuredError = nil
            loadingFeatured = true
            loadedFeaturedScopeKey = scopeKey
        } else if forceRefresh {
            heroPrefetchTask?.cancel()
            prefetchedHeroMeta = [:]
            prefetchedHeroRatings = [:]
        }

        guard let client = model.client else { return }
        let viewing = ViewingLimit.active(for: model)
        loadingFeatured = featured.isEmpty
        featuredError = nil

        if case .genre(let genre, let onlyType) = filter {
            if let onlyType {
                do {
                    let fetched = try await client.catalog(kind: onlyType, id: "popular", skip: 0, genre: genre)
                    let withArt = fetched.filter { $0.background != nil || $0.poster != nil }
                    let allowed = await ViewingLimitCertificationResolver.shared.filterCards(withArt, limit: viewing, client: client)
                    guard !Task.isCancelled else { return }
                    featured = deduplicated(allowed, limit: 6)
                } catch {
                    if !Task.isCancelled {
                        if featured.isEmpty {
                            featuredError = error.localizedDescription
                        }
                    }
                }
            } else {
                async let seriesResult: Result<[Card], Error> = {
                    do { return .success(try await client.catalog(kind: "series", id: "popular", skip: 0, genre: genre)) }
                    catch { return .failure(error) }
                }()
                async let moviesResult: Result<[Card], Error> = {
                    do { return .success(try await client.catalog(kind: "movie", id: "popular", skip: 0, genre: genre)) }
                    catch { return .failure(error) }
                }()
                let sRes = await seriesResult
                let mRes = await moviesResult
                let sRaw = ((try? sRes.get()) ?? []).filter { $0.background != nil || $0.poster != nil }
                let mRaw = ((try? mRes.get()) ?? []).filter { $0.background != nil || $0.poster != nil }
                let sArr = Array(await ViewingLimitCertificationResolver.shared.filterCards(sRaw, limit: viewing, client: client).prefix(4))
                let mArr = Array(await ViewingLimitCertificationResolver.shared.filterCards(mRaw, limit: viewing, client: client).prefix(4))
                guard !Task.isCancelled else { return }
                let merged = interleave(sArr, mArr, limit: 6)
                if !merged.isEmpty {
                    featured = merged
                } else if case .failure(let err) = sRes, case .failure = mRes {
                    if !Task.isCancelled, featured.isEmpty {
                        featuredError = err.localizedDescription
                    }
                } else {
                    featured = []
                }
            }
            withAnimation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion)) {
                syncHeroSelection(to: displayedFeatured)
                loadingFeatured = false
            }
            prefetchHeroResources(for: displayedFeatured)
            return
        }

        async let seriesResult: Result<[Card], Error> = {
            do { return .success(try await client.catalog(kind: "series", id: "trending", skip: 0, genre: nil)) }
            catch { return .failure(error) }
        }()
        async let moviesResult: Result<[Card], Error> = {
            do { return .success(try await client.catalog(kind: "movie", id: "trending", skip: 0, genre: nil)) }
            catch { return .failure(error) }
        }()

        let sRes = await seriesResult
        let mRes = await moviesResult
        let sRaw = ((try? sRes.get()) ?? []).filter { $0.background != nil || $0.poster != nil }
        let mRaw = ((try? mRes.get()) ?? []).filter { $0.background != nil || $0.poster != nil }
        let sAllowed = await ViewingLimitCertificationResolver.shared.filterCards(sRaw, limit: viewing, client: client)
        let mAllowed = await ViewingLimitCertificationResolver.shared.filterCards(mRaw, limit: viewing, client: client)
        let sArr = Array(sAllowed.prefix(4))
        let mArr = Array(mAllowed.prefix(4))
        guard !Task.isCancelled else { return }

        // Seed Discover's default trending hero and shelves immediately so Home → Discover renders on frame 0.
        if !mAllowed.isEmpty {
            let movieShelfKey = BrowseShelfSessionCache.key(shelfKey: "disc:movie:trending", model: model)
            BrowseShelfSessionCache.store(mAllowed, for: movieShelfKey)
            if let movieHero = mAllowed.first {
                let heroKey = BrowseHeroSessionCache.key(contentType: "movie", genre: nil, model: model)
                if forceRefresh || BrowseHeroSessionCache.entry(for: heroKey)?.card.id != movieHero.id {
                    BrowseHeroSessionCache.store(
                        BrowseHeroSessionCache.Entry(card: movieHero, tint: nil, meta: nil, ratings: nil),
                        for: heroKey
                    )
                }
            }
        }
        if !sAllowed.isEmpty {
            let seriesShelfKey = BrowseShelfSessionCache.key(shelfKey: "disc:series:trending", model: model)
            BrowseShelfSessionCache.store(sAllowed, for: seriesShelfKey)
            if let seriesHero = sAllowed.first {
                let heroKey = BrowseHeroSessionCache.key(contentType: "series", genre: nil, model: model)
                if forceRefresh || BrowseHeroSessionCache.entry(for: heroKey)?.card.id != seriesHero.id {
                    BrowseHeroSessionCache.store(
                        BrowseHeroSessionCache.Entry(card: seriesHero, tint: nil, meta: nil, ratings: nil),
                        for: heroKey
                    )
                }
            }
        }

        let merged = interleave(sArr, mArr, limit: 6)
        withAnimation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion)) {
            if !merged.isEmpty {
                featured = merged
            } else if case .failure(let err) = sRes, case .failure = mRes {
                if featured.isEmpty {
                    featuredError = err.localizedDescription
                }
            } else {
                featured = []
            }
            syncHeroSelection(to: displayedFeatured)
            loadingFeatured = false
        }
        prefetchHeroResources(for: displayedFeatured)
        scheduleSiblingTabPrewarm(movieHero: mAllowed.first)
    }

    /// Warms Swift-level session caches for Discover & Anime (hero, shelves, `animeHome`, `todaySchedule`,
    /// `ArtTint`, and top artwork) at `.utility` priority right after Home settles so first tab visits
    /// render warm on frame 0 with zero blank flash or delayed shelf jump.
    private func scheduleSiblingTabPrewarm(movieHero: Card?) {
        guard let client = model.client else { return }
        let viewing = ViewingLimit.active(for: model)
        let dayStart = Calendar.current.startOfDay(for: .now)
        let timeZoneID = TimeZone.current.identifier
        let storedMature = UserDefaults.standard.string(forKey: AnimeCatalogHelpers.matureContentStorageKey) ?? "show"
        let matureMode = AnimeCatalogHelpers.effectiveMatureMode(stored: storedMature, viewingLimit: viewing)
        let scopeKey = "\(BrowseSessionScope.browseScopeKey(model: model))|\(model.settings.tmdbAnimeCatalogs)|\(matureMode)|\(Int(dayStart.timeIntervalSince1970))|\(timeZoneID)"
        guard prewarmedSiblingScopeKey != scopeKey else { return }
        prewarmedSiblingScopeKey = scopeKey

        let isBillboard = usesBillboardHero
        let heroPixelSize = isBillboard ? 1600 : 1200
        let fetchRatings = model.settings.ratingsEnabled && model.settings.ratingsOnHero
        let animeKey = AnimeHubSessionCache.key(
            model: model,
            dayStart: dayStart,
            timeZoneID: timeZoneID,
            effectiveMatureMode: matureMode
        )
        let movieHeroKey = BrowseHeroSessionCache.key(contentType: "movie", genre: nil, model: model)
        let moviePopularKey = BrowseShelfSessionCache.key(shelfKey: "disc:movie:popular", model: model)

        siblingTabPrewarmTask?.cancel()
        siblingTabPrewarmTask = Task(priority: .utility) {
            try? await Task.sleep(for: .milliseconds(350))
            guard !Task.isCancelled else { return }

            // 1. Warm Discover default hero art/tint/meta + popular shelf.
            if let movieHero {
                let artURL = movieHero.background ?? movieHero.poster
                if let artURL {
                    await ImagePipeline.shared.prefetch(urls: [artURL], maxPixelSize: heroPixelSize)
                }
                if let logo = movieHero.logo, !logo.isEmpty {
                    await ImagePipeline.shared.prefetch(urls: [logo], maxPixelSize: 640)
                }
                let needsMeta = isBillboard || (movieHero.logo ?? "").isEmpty
                let wantRatings = fetchRatings && movieHero.id.hasPrefix("tt")
                async let tintFetch: ArtTint? = ArtTintExtractor.shared.tint(for: artURL)
                async let metaFetch: Title? = needsMeta ? (try? await client.meta(kind: movieHero.kind, id: movieHero.id)) : nil
                async let ratingsFetch: TitleRatings? = wantRatings ? await client.ratings(imdbId: movieHero.id, kind: movieHero.kind) : nil
                async let popularMoviesRaw: [Card] = (try? await client.catalog(kind: "movie", id: "popular", skip: 0, genre: nil)) ?? []

                let (tint, meta, ratings, popularRaw) = await (tintFetch, metaFetch, ratingsFetch, popularMoviesRaw)
                guard !Task.isCancelled else { return }
                BrowseHeroSessionCache.store(
                    BrowseHeroSessionCache.Entry(card: movieHero, tint: tint, meta: meta, ratings: ratings),
                    for: movieHeroKey
                )
                if let fetchedLogo = meta?.card.logo, !fetchedLogo.isEmpty {
                    await ImagePipeline.shared.prefetch(urls: [fetchedLogo], maxPixelSize: 640)
                }
                if !popularRaw.isEmpty {
                    var seen = Set<String>()
                    let deduped = popularRaw.filter { ($0.poster != nil || $0.background != nil) && seen.insert($0.id).inserted }
                    let allowedPop = await ViewingLimitCertificationResolver.shared.filterCards(deduped, limit: viewing, client: client)
                    guard !Task.isCancelled else { return }
                    BrowseShelfSessionCache.store(allowedPop, for: moviePopularKey)
                    let popURLs = allowedPop.prefix(8).compactMap { $0.poster ?? $0.background }
                    if !popURLs.isEmpty {
                        await ImagePipeline.shared.prefetch(urls: popURLs, maxPixelSize: 640)
                    }
                }
            }

            // 2. Warm Anime Hub feed + local today schedule + hero artwork & tint atomically.
            guard !Task.isCancelled, AnimeHubSessionCache.entry(for: animeKey) == nil else { return }
            async let feedTask: AnimeHomeFeed? = try? await client.animeHome(includeEvergreen: true)
            async let todayTask: [AnimeCard] = AnimeCatalogHelpers.fetchLocalTodaySchedule(client: client, now: .now)
            let (fetchedFeed, fetchedToday) = await (feedTask, todayTask)
            guard !Task.isCancelled, let fetchedFeed else { return }

            let resolvedFeed: AnimeHomeFeed
            if viewing.isRestricted {
                let season = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.season, limit: viewing, client: client)
                let trending = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.trending, limit: viewing, client: client)
                let upcoming = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.upcoming, limit: viewing, client: client)
                let top = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.top, limit: viewing, client: client)
                let popular = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.popular, limit: viewing, client: client)
                let movies = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.movies, limit: viewing, client: client)
                guard !Task.isCancelled else { return }
                resolvedFeed = AnimeHomeFeed(
                    season: season,
                    trending: trending,
                    upcoming: upcoming,
                    top: top,
                    popular: popular,
                    movies: movies
                )
            } else {
                resolvedFeed = fetchedFeed
            }

            let allowedToday = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedToday, limit: viewing, client: client)
            guard !Task.isCancelled else { return }
            let dedupToday = AnimeCatalogHelpers.deduplicated(allowedToday)

            let heroPool = AnimeCatalogHelpers.filterMature(
                AnimeCatalogHelpers.deduplicated(resolvedFeed.trending + resolvedFeed.season),
                mode: matureMode
            )
            let firstHero = heroPool.first {
                isBillboard
                    ? ($0.background != nil || $0.posterFallback != nil || $0.poster != nil)
                    : ($0.posterFallback != nil || $0.poster != nil)
            } ?? heroPool.first
            let heroArtURL: String? = firstHero.flatMap {
                isBillboard ? ($0.background ?? $0.posterFallback ?? $0.poster) : ($0.posterFallback ?? $0.background ?? $0.poster)
            }
            if let heroArtURL {
                await ImagePipeline.shared.prefetch(urls: [heroArtURL], maxPixelSize: heroPixelSize)
            }
            let animeTint = await ArtTintExtractor.shared.tint(for: heroArtURL)
            guard !Task.isCancelled else { return }

            AnimeHubSessionCache.store(
                AnimeHubSessionCache.Entry(
                    feed: resolvedFeed,
                    todaySchedule: dedupToday,
                    tint: animeTint,
                    logos: [:]
                ),
                for: animeKey
            )

            let airingURLs = dedupToday.prefix(6).compactMap { $0.background ?? $0.posterFallback ?? $0.poster }
            let posterURLs = (resolvedFeed.season.prefix(6) + resolvedFeed.trending.prefix(6))
                .compactMap { $0.poster ?? $0.posterFallback ?? $0.background }
            let combined = airingURLs + Array(posterURLs)
            if !combined.isEmpty {
                await ImagePipeline.shared.prefetch(urls: combined, maxPixelSize: 640)
            }
        }
    }

    private func prefetchHeroResources(for items: [Card]) {
        guard !items.isEmpty else { return }
        let artPixelSize = usesBillboardHero ? 1600 : 1200
        let artURLs = items.prefix(4).compactMap { $0.background ?? $0.poster }
        let logoURLs = items.prefix(4).compactMap { ($0.logo?.isEmpty == false) ? $0.logo : nil }
        let fetchRatings = model.settings.ratingsEnabled && model.settings.ratingsOnHero
        let isBillboard = usesBillboardHero
        let client = model.client

        heroPrefetchTask?.cancel()
        heroPrefetchTask = Task(priority: .utility) {
            if !artURLs.isEmpty {
                await ImagePipeline.shared.prefetch(urls: artURLs, maxPixelSize: artPixelSize)
            }
            if !logoURLs.isEmpty {
                await ImagePipeline.shared.prefetch(urls: logoURLs, maxPixelSize: 640)
            }
            guard let client, !Task.isCancelled else { return }

            let metaTargets = items.filter { card in
                let needsLogo = (card.logo ?? "").isEmpty
                return (isBillboard || needsLogo) && prefetchedHeroMeta[card.id] == nil
            }
            let ratingTargets = fetchRatings
                ? items.filter { $0.id.hasPrefix("tt") && prefetchedHeroRatings[$0.id] == nil }
                : []

            var newMeta: [String: Title] = [:]
            var newRatings: [String: TitleRatings] = [:]
            var discoveredLogos: [String] = []

            await withTaskGroup(of: (String, Title?, TitleRatings?).self) { group in
                let maxConcurrent = 3
                let allIds = Array(Set(metaTargets.map(\.id) + ratingTargets.map(\.id)))
                let byId = Dictionary(uniqueKeysWithValues: items.map { ($0.id, $0) })
                let metaIdSet = Set(metaTargets.map(\.id))
                let ratingIdSet = Set(ratingTargets.map(\.id))
                var nextIdx = 0

                func enqueueNext() {
                    guard nextIdx < allIds.count else { return }
                    let id = allIds[nextIdx]
                    nextIdx += 1
                    guard let card = byId[id] else { return }
                    let wantMeta = metaIdSet.contains(id)
                    let wantRatings = ratingIdSet.contains(id)
                    group.addTask {
                        async let metaFetch: Title? = wantMeta ? (try? await client.meta(kind: card.kind, id: id)) : nil
                        async let ratingsFetch: TitleRatings? = wantRatings ? await client.ratings(imdbId: id, kind: card.kind) : nil
                        return (id, await metaFetch, await ratingsFetch)
                    }
                }

                for _ in 0..<min(maxConcurrent, allIds.count) {
                    enqueueNext()
                }

                for await (id, meta, ratings) in group {
                    if Task.isCancelled {
                        group.cancelAll()
                        return
                    }
                    if let meta {
                        newMeta[id] = meta
                        if let logo = meta.card.logo, !logo.isEmpty {
                            discoveredLogos.append(logo)
                        }
                    }
                    if let ratings {
                        newRatings[id] = ratings
                    }
                    enqueueNext()
                }
            }

            guard !Task.isCancelled else { return }
            if !discoveredLogos.isEmpty {
                await ImagePipeline.shared.prefetch(urls: discoveredLogos, maxPixelSize: 640)
            }
            if !newMeta.isEmpty {
                var merged = prefetchedHeroMeta
                for (k, v) in newMeta { merged[k] = v }
                prefetchedHeroMeta = merged
            }
            if !newRatings.isEmpty {
                var merged = prefetchedHeroRatings
                for (k, v) in newRatings { merged[k] = v }
                prefetchedHeroRatings = merged
            }
        }
    }

    private func deduplicated(_ list: [Card], limit: Int) -> [Card] {
        var seen = Set<String>()
        var out: [Card] = []
        for card in list where seen.insert(card.id).inserted {
            out.append(card)
            if out.count >= limit { break }
        }
        return out
    }

    private func interleave(_ a: [Card], _ b: [Card], limit: Int) -> [Card] {
        var seen = Set<String>()
        var out: [Card] = []
        for i in 0..<max(a.count, b.count) {
            if i < a.count, seen.insert(a[i].id).inserted { out.append(a[i]) }
            if out.count >= limit { break }
            if i < b.count, seen.insert(b[i].id).inserted { out.append(b[i]) }
            if out.count >= limit { break }
        }
        return out
    }
}

private struct SoftTopScrollEdgeModifier: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 26.0, *) {
            content.scrollEdgeEffectStyle(.soft, for: .top)
        } else {
            content
        }
    }
}

struct HeroScrollPhaseTracker: ViewModifier {
    @Binding var isDragging: Bool

    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content.onScrollPhaseChange { _, newPhase in
                let dragging = newPhase == .interacting || newPhase == .decelerating
                if dragging != isDragging {
                    isDragging = dragging
                }
            }
        } else {
            content
        }
    }
}

/// Drives shared press state across a card surface and sibling CTA/menu overlays so pressing the
/// card animates the whole card coherently without desynchronizing sibling overlays.
struct PolarSharedCardPressStyle: ButtonStyle {
    @Binding var isPressed: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .onChange(of: configuration.isPressed) { _, pressed in
                if isPressed != pressed {
                    isPressed = pressed
                }
            }
    }
}

// MARK: - Continue Watching Card (Unified r12 Widescreen Card with Title Logo & `•••` Menu)

private struct ContinueWatchingCard: View {
    let item: Resume
    @Bindable var model: AppModel
    var cardWidth: CGFloat = 276
    let isLaunching: Bool
    let onResume: () -> Void

    @Environment(\.titleDrawer) private var drawer
    @Environment(\.motionReduced) private var reduceMotion
    @State private var resolvedLogoURL: String?
    @State private var resolvedLogoScopeKey = ""
    @State private var isCardPressed = false
    @State private var box = ScreenFrameBox()

    private var metadataLine: String {
        AppleTVContinueWatchingCard<EmptyView>.formatMetadata(
            season: item.season,
            episode: item.episode,
            position: item.position,
            duration: item.duration
        )
    }

    var body: some View {
        let artURL = item.background ?? item.poster
        let shape = RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)

        ZStack(alignment: .topTrailing) {
            Button {
                guard !isLaunching else { return }
                PolarHaptics.impact(.light)
                onResume()
            } label: {
                AppleTVContinueWatchingCard(
                    title: item.name,
                    metadata: metadataLine,
                    imageURL: artURL,
                    logoURL: resolvedLogoURL,
                    progress: item.progressFraction
                )
                .frame(width: cardWidth)
            }
            .buttonStyle(PolarSharedCardPressStyle(isPressed: $isCardPressed))
            .disabled(isLaunching)
            .accessibilityLabel(
                PolarL10n.format("apple_browse.a11yResumeTitle", defaultValue: "Resume %1$@", item.name)
            )

            // Top-right 28pt overflow circle nested inside a guaranteed 44×44pt HIG hit target —
            // kept as a sibling above the card Button so Menu interactions remain independent.
            Menu {
                CardContextMenu(
                    card: item.asCard,
                    model: model,
                    resume: item,
                    onQuickPlay: onResume
                )
            } label: {
                ZStack(alignment: .topTrailing) {
                    Color.clear
                    Image(systemName: "ellipsis")
                        .font(.polar(13, weight: .bold, relativeTo: .caption))
                        .foregroundStyle(Color.white.opacity(0.92))
                        .frame(width: 28, height: 28)
                        .background(
                            Color(red: 18.0 / 255.0, green: 18.0 / 255.0, blue: 20.0 / 255.0).opacity(0.68),
                            in: Circle()
                        )
                        .overlay(
                            Circle().strokeBorder(Color.white.opacity(0.16), lineWidth: 1)
                        )
                        .padding(.top, 8)
                        .padding(.trailing, 8)
                }
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
            }
            .dynamicTypeSize(...DynamicTypeSize.accessibility2)
            .accessibilityLabel(
                PolarL10n.format("apple_browse.a11yMoreOptionsFor", defaultValue: "More options for %1$@", item.name)
            )
            .accessibilityHint(
                PolarL10n.string("apple_browse.a11yCardMenuHint", defaultValue: "Shows playback and library actions")
            )

            if isLaunching {
                shape
                    .fill(PolarColors.onArtworkCanvas.opacity(0.45))
                    .overlay(
                        ProgressView()
                            .controlSize(.regular)
                            .tint(PolarColors.onArtworkInk)
                    )
                    .allowsHitTesting(false)
            }
        }
        .frame(width: cardWidth)
        .contentShape(.contextMenuPreview, shape)
        .contextMenu {
            CardContextMenu(
                card: item.asCard,
                model: model,
                resume: item,
                onQuickPlay: onResume
            )
        }
        .trackScreenFrame(box)
        .scaleEffect(isCardPressed && !reduceMotion ? 0.97 : 1)
        .opacity(isCardPressed ? 0.92 : 1)
        .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.press, value: isCardPressed)
        .accessibilityElement(children: .contain)
        .accessibilityAction(named: PolarL10n.string("apple_browse.openDetails", defaultValue: "Open Details")) {
            let frame = box.frame
            let origin = frame.width > 1
                ? TitleDrawerOrigin(frame: frame, imageURL: artURL, cornerRadius: PolarRadii.card, box: box)
                : nil
            drawer?.open(
                card: item.asCard,
                origin: origin,
                initialSeason: item.season.map(Int.init),
                initialEpisode: item.episode.map(Int.init),
                initialVideoId: item.videoId
            )
        }
        .opacity(box.hidden ? 0 : 1)
        .task(id: "\(item.metaId)|\(model.indexSource)|\(model.settings.language)") {
            let key = "\(item.metaId)|\(model.indexSource)|\(model.settings.language)"
            if resolvedLogoScopeKey != key {
                resolvedLogoURL = nil
                resolvedLogoScopeKey = key
            }
            guard resolvedLogoURL == nil, let client = model.client else { return }
            if let meta = try? await client.meta(kind: item.kind, id: item.metaId),
               let logo = meta.card.logo, !logo.isEmpty {
                guard !Task.isCancelled, resolvedLogoScopeKey == key else { return }
                resolvedLogoURL = logo
            }
        }
    }
}

// MARK: - Hero / Billboard Card

enum HeroCardLayout: Equatable {
    case portrait
    case billboard
}

/// Shared Hero card supporting Phone Portrait (`345:498`, `r16`, centered logo with `PolarLogoSpot.heroCentered`,
/// lighter bottom shade, equal `40pt` capsule CTAs) and iPad / Phone Landscape Widescreen Billboard (`2.353`,
/// `r12`, left-aligned body with 40% right inset, 3-line description, left + bottom shade, `236×40` primary CTA).
struct NetflixHeroCard: View {
    let card: Card
    @Bindable var model: AppModel
    var anime: AnimeCard? = nil
    var genreTag: String? = nil
    var isResumable: Bool = false
    var isQuickPlaying: Bool = false
    var layout: HeroCardLayout = .portrait
    var heroWidth: CGFloat? = nil
    var prefetchedMeta: Title? = nil
    var prefetchedRatings: TitleRatings? = nil
    var refreshNonce: Int = 0
    let onQuickPlay: () -> Void

    @Environment(\.titleDrawer) private var drawer
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarFontFamily) private var fontFamily
    @Environment(\.motionReduced) private var reduceMotion
    @State private var box = ScreenFrameBox()
    @State private var isCardPressed = false
    @State private var measuredCardWidth: CGFloat = 345
    @State private var heroRatings: TitleRatings?
    @State private var heroRatingsScopeKey: String?
    @State private var heroDescription: String?
    @State private var heroGenres: [String] = []
    @State private var heroMetaLogoURL: String?
    @State private var heroMetaScopeKey: String?

    private var effectiveCardWidth: CGFloat {
        heroWidth ?? measuredCardWidth
    }

    private var cornerRadius: CGFloat {
        layout == .billboard ? PolarRadii.billboard : PolarRadii.heroCard
    }

    private var isCompactLandscapeBillboard: Bool {
        layout == .billboard && (horizontalSizeClass != .regular || verticalSizeClass == .compact)
    }

    private var currentRatingsScopeKey: String {
        "\(card.id)|\(refreshNonce)"
    }

    private var currentMetaScopeKey: String {
        "\(card.id)|\(model.indexSource)|\(model.settings.language)|\(refreshNonce)"
    }

    private var effectiveRatings: TitleRatings? {
        if let prefetchedRatings { return prefetchedRatings }
        return heroRatingsScopeKey == currentRatingsScopeKey ? heroRatings : nil
    }

    private var effectiveDescription: String? {
        if let raw = prefetchedMeta?.description?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty {
            return raw
        }
        return heroMetaScopeKey == currentMetaScopeKey ? heroDescription : nil
    }

    private var effectiveGenres: [String] {
        if let prefetchedMeta, !prefetchedMeta.genres.isEmpty {
            return Array(prefetchedMeta.genres.prefix(2))
        }
        return heroMetaScopeKey == currentMetaScopeKey ? heroGenres : []
    }

    private var resolvedLogoURL: String? {
        if let direct = card.logo, !direct.isEmpty { return direct }
        if let animeLogo = anime?.logo, !animeLogo.isEmpty { return animeLogo }
        if let prefetchedLogo = prefetchedMeta?.card.logo, !prefetchedLogo.isEmpty { return prefetchedLogo }
        if heroMetaScopeKey == currentMetaScopeKey, let metaLogo = heroMetaLogoURL, !metaLogo.isEmpty {
            return metaLogo
        }
        return nil
    }

    private var reservesRatingsSlot: Bool {
        model.settings.ratingsEnabled && model.settings.ratingsOnHero && card.id.hasPrefix("tt")
    }

    var body: some View {
        let artURL = card.background ?? card.poster
        let playTitle = isResumable ? L10n.Detail.resume : L10n.Detail.play
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)

        ZStack(alignment: layout == .billboard ? .bottomLeading : .bottom) {
            Button {
                PolarHaptics.impact(.light, intensity: 0.65)
                openDrawer(artURL: artURL)
            } label: {
                Group {
                    if layout == .billboard {
                        billboardCardSurface(artURL: artURL)
                    } else {
                        portraitCardSurface(artURL: artURL)
                    }
                }
                .environment(\.colorScheme, .dark)
                .clipShape(shape)
                .overlay(
                    shape.strokeBorder(
                        Color.white.opacity(layout == .billboard ? 0.16 : 0.22),
                        lineWidth: 1
                    )
                )
                .background(shape.fill(PolarColors.onArtworkCanvas))
                .contentShape(shape)
            }
            .buttonStyle(PolarSharedCardPressStyle(isPressed: $isCardPressed))
            .contentShape(.hoverEffect, shape)
            .hoverEffect(.highlight)
            .accessibilityLabel(card.name)
            .accessibilityHint(PolarL10n.string("apple_browse.openDetails", defaultValue: "Open Details"))

            // Interactive Play / My List buttons mounted as siblings above the card Button.
            Group {
                if layout == .billboard {
                    billboardCTARow(playTitle: playTitle)
                } else {
                    portraitCTARow(playTitle: playTitle)
                }
            }
            .environment(\.colorScheme, .dark)
        }
        .contentShape(.contextMenuPreview, shape)
        .contextMenu {
            CardContextMenu(card: card, model: model, onQuickPlay: onQuickPlay, anime: anime)
        }
        .background {
            shape
                .fill(PolarColors.onArtworkCanvas)
                .shadow(
                    color: .black.opacity(layout == .billboard ? 0.34 : 0.36),
                    radius: layout == .billboard ? 10 : 12,
                    y: layout == .billboard ? 6 : 8
                )
        }
        .trackScreenFrame(box)
        .scaleEffect(isCardPressed && !reduceMotion ? 0.985 : 1)
        .opacity(isCardPressed ? 0.92 : 1)
        .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.press, value: isCardPressed)
        .modifier(OptionalWidthMeasureModifier(enabled: heroWidth == nil, width: $measuredCardWidth))
        .task(id: "\(currentRatingsScopeKey)|\(model.settings.ratingsOnHero && model.settings.ratingsEnabled)|\(prefetchedRatings != nil)") {
            let targetKey = currentRatingsScopeKey
            let targetId = card.id
            if heroRatingsScopeKey != targetKey {
                heroRatings = nil
                heroRatingsScopeKey = nil
            }
            guard prefetchedRatings == nil,
                  model.settings.ratingsOnHero,
                  model.settings.ratingsEnabled,
                  heroRatingsScopeKey != targetKey,
                  targetId.hasPrefix("tt"),
                  let client = model.client else { return }
            let fetched = await client.ratings(imdbId: targetId, kind: card.kind)
            guard !Task.isCancelled, currentRatingsScopeKey == targetKey else { return }
            heroRatings = fetched
            heroRatingsScopeKey = targetKey
        }
        .task(id: "\(currentMetaScopeKey)|\(layout == .billboard)|\((card.logo ?? anime?.logo ?? "").isEmpty)|\(prefetchedMeta != nil)") {
            let targetKey = currentMetaScopeKey
            let targetId = card.id
            if heroMetaScopeKey != targetKey {
                heroDescription = nil
                heroGenres = []
                heroMetaLogoURL = nil
                heroMetaScopeKey = nil
            }
            let needsLogo = (card.logo ?? anime?.logo ?? "").isEmpty
            guard prefetchedMeta == nil, layout == .billboard || needsLogo, let client = model.client else { return }
            guard heroMetaScopeKey != targetKey else { return }
            if let meta = try? await client.meta(kind: card.kind, id: targetId) {
                guard !Task.isCancelled, currentMetaScopeKey == targetKey else { return }
                let trimmed = meta.description?.trimmingCharacters(in: .whitespacesAndNewlines)
                heroDescription = (trimmed?.isEmpty == false) ? trimmed : nil
                heroGenres = Array(meta.genres.prefix(2))
                if let fetchedLogo = meta.card.logo, !fetchedLogo.isEmpty {
                    heroMetaLogoURL = fetchedLogo
                }
                heroMetaScopeKey = targetKey
            }
        }
        .accessibilityElement(children: .contain)
        .opacity(box.hidden ? 0 : 1)
    }

    @ViewBuilder
    private func portraitCardSurface(artURL: String?) -> some View {
        let cardWidth = effectiveCardWidth
        ZStack(alignment: .bottom) {
            PolarImage(url: artURL, maxPixelSize: 1200)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()

            // Lighter calibrated bottom shade (`clear -> 42%`, `.28@64%`, `.80@100%`) — eliminates heavy dark band.
            LinearGradient(
                stops: [
                    .init(color: .clear, location: 0.42),
                    .init(color: Color.black.opacity(0.28), location: 0.64),
                    .init(color: Color.black.opacity(0.80), location: 1.00),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
            .allowsHitTesting(false)

            VStack(spacing: 14) {
                PolarTitleLogo(
                    logoURL: resolvedLogoURL,
                    backdropURL: artURL,
                    title: card.name,
                    spot: .heroCentered,
                    maxHeight: 104,
                    alignment: .center,
                    fallbackFont: .polar(34, weight: .heavy, relativeTo: .largeTitle)
                )
                .frame(maxWidth: max(200, (cardWidth * 0.84).rounded()), minHeight: 56, maxHeight: 104, alignment: .bottom)

                heroMetadataLine(extraGenres: [])

                if reservesRatingsSlot {
                    ZStack {
                        if let ratings = effectiveRatings {
                            RatingPillsRow(ratings: ratings, settings: model.settings, onArtwork: true)
                                .frame(maxWidth: .infinity)
                                .transition(.opacity)
                        }
                    }
                    .frame(minHeight: 24)
                    .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: effectiveRatings != nil)
                }

                // Exact height reserved for the sibling Play / My List row.
                Color.clear
                    .frame(height: 40)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 16)
        }
    }

    private func portraitCTARow(playTitle: String) -> some View {
        HStack(spacing: 8) {
            PolarHeroGlassButton(prominent: true, height: 40) {
                PolarHaptics.impact(.light)
                onQuickPlay()
            } label: {
                if isQuickPlaying {
                    ProgressView()
                        .controlSize(.small)
                        .tint(PolarColors.onArtworkPillInk)
                } else {
                    Image(systemName: "play.fill")
                        .font(.polar(14, weight: .bold, relativeTo: .subheadline))
                }
                Text(playTitle)
                    .lineLimit(1)
                    .minimumScaleFactor(0.85)
            }
            .disabled(isQuickPlaying)
            .accessibilityLabel(
                isResumable
                    ? PolarL10n.format("apple_browse.a11yResumeTitle", defaultValue: "Resume %1$@", card.name)
                    : PolarL10n.format("apple_browse.a11yPlayTitle", defaultValue: "Play %1$@", card.name)
            )

            HeroMyListButton(card: card, model: model, height: 40)
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 16)
    }

    @ViewBuilder
    private func billboardCardSurface(artURL: String?) -> some View {
        let cardWidth = effectiveCardWidth
        let compact = isCompactLandscapeBillboard
        let rightInset = max(16, (cardWidth * 0.40).rounded())
        let maxLogoWidth = min(452, max(200, cardWidth - rightInset - 16))
        let displayGenres: [String] = genreTag.map { [$0] } ?? effectiveGenres
        let ctaReserveHeight: CGFloat = (compact ? 36 : 40) + (compact ? 2 : 4)
        let metaResolved = prefetchedMeta != nil || heroMetaScopeKey == currentMetaScopeKey

        ZStack(alignment: .bottomLeading) {
            PolarImage(url: artURL, maxPixelSize: 1600)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()

            // Left editorial shade (`.62 -> .36@30% -> clear@58%`)
            LinearGradient(
                stops: [
                    .init(color: Color.black.opacity(0.62), location: 0.00),
                    .init(color: Color.black.opacity(0.36), location: 0.30),
                    .init(color: .clear, location: 0.58),
                ],
                startPoint: .leading,
                endPoint: .trailing
            )
            .allowsHitTesting(false)

            // Bottom editorial shade (`clear@45% -> .56@100%`)
            LinearGradient(
                stops: [
                    .init(color: .clear, location: 0.45),
                    .init(color: Color.black.opacity(0.56), location: 1.00),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
            .allowsHitTesting(false)

            VStack(alignment: .leading, spacing: compact ? 6 : 12) {
                VStack(alignment: .leading, spacing: compact ? 5 : 12) {
                    PolarTitleLogo(
                        logoURL: resolvedLogoURL,
                        backdropURL: artURL,
                        title: card.name,
                        spot: .hero,
                        maxHeight: compact ? 54 : 130,
                        alignment: .leading,
                        fallbackFont: .polar(compact ? 26 : 48, weight: .heavy, relativeTo: .largeTitle)
                    )
                    .frame(
                        maxWidth: maxLogoWidth,
                        minHeight: compact ? 38 : 68,
                        maxHeight: compact ? 54 : 130,
                        alignment: .bottomLeading
                    )

                    heroMetadataLine(extraGenres: displayGenres)

                    if reservesRatingsSlot {
                        ZStack(alignment: .leading) {
                            if let ratings = effectiveRatings {
                                RatingPillsRow(ratings: ratings, settings: model.settings, onArtwork: true)
                                    .transition(.opacity)
                            }
                        }
                        .frame(minHeight: 24, alignment: .leading)
                        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: effectiveRatings != nil)
                    }

                    if !compact, (!metaResolved || effectiveDescription != nil) {
                        ZStack(alignment: .topLeading) {
                            if let description = effectiveDescription, !description.isEmpty {
                                Text(description)
                                    .polarText(.body)
                                    .foregroundStyle(PolarColors.onArtworkInk.opacity(0.86))
                                    .lineLimit(3)
                                    .multilineTextAlignment(.leading)
                                    .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                                    .transition(.opacity)
                            }
                        }
                        .frame(minHeight: 42, alignment: .topLeading)
                        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: effectiveDescription != nil)
                    }
                }
                .padding(.trailing, max(0, rightInset - 16))

                Color.clear
                    .frame(height: ctaReserveHeight)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, compact ? 12 : 16)
        }
    }

    private func billboardCTARow(playTitle: String) -> some View {
        let cardWidth = effectiveCardWidth
        let compact = isCompactLandscapeBillboard
        let targetButtonWidth: CGFloat = compact ? 164 : 236
        let buttonWidth = min(targetButtonWidth, max(120, floor((cardWidth - 32 - 10) / 2.0)))

        return HStack(spacing: 10) {
            PolarHeroGlassButton(prominent: true, height: compact ? 36 : 40) {
                PolarHaptics.impact(.light)
                onQuickPlay()
            } label: {
                if isQuickPlaying {
                    ProgressView()
                        .controlSize(.small)
                        .tint(PolarColors.onArtworkPillInk)
                } else {
                    Image(systemName: "play.fill")
                        .font(.polar(14, weight: .bold, relativeTo: .subheadline))
                }
                Text(playTitle)
                    .lineLimit(1)
                    .minimumScaleFactor(0.85)
            }
            .frame(width: buttonWidth)
            .disabled(isQuickPlaying)
            .accessibilityLabel(
                isResumable
                    ? PolarL10n.format("apple_browse.a11yResumeTitle", defaultValue: "Resume %1$@", card.name)
                    : PolarL10n.format("apple_browse.a11yPlayTitle", defaultValue: "Play %1$@", card.name)
            )

            HeroMyListButton(
                card: card,
                model: model,
                height: compact ? 36 : 40,
                fixedWidth: buttonWidth
            )
        }
        .padding(.horizontal, 16)
        .padding(.bottom, compact ? 12 : 16)
    }

    private func heroMetadataLine(extraGenres: [String]) -> some View {
        let genres: [String] = if !extraGenres.isEmpty {
            extraGenres
        } else if let genreTag, !genreTag.isEmpty {
            [genreTag]
        } else {
            []
        }

        return HStack(spacing: 7) {
            Text(PolarCatalogL10n.mediaKindLabel(card.kind))
                .font(.polar(14.5, weight: .bold, relativeTo: .subheadline, family: fontFamily))
            ForEach(genres, id: \.self) { genre in
                heroDotSeparator
                Text(PolarCatalogL10n.genreLabel(genre))
            }
            if let year = card.releaseInfo, !year.isEmpty {
                heroDotSeparator
                Text(year)
                    .monospacedDigit()
            }
            if model.settings.ratingsEnabled, model.settings.ratingsImdb, let rating = card.rating, !rating.isEmpty {
                heroDotSeparator
                HStack(spacing: 3) {
                    Image(systemName: "star.fill")
                        .font(.polar(10, weight: .bold, relativeTo: .caption2, family: fontFamily))
                        .foregroundStyle(PolarColors.imdbGold)
                    Text(rating)
                        .font(.polar(14.5, weight: .semibold, relativeTo: .subheadline, family: fontFamily).monospacedDigit())
                }
            }
        }
        .polarText(.meta)
        .foregroundStyle(PolarColors.onArtworkInk.opacity(0.92))
        .lineLimit(1)
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
    }

    private var heroDotSeparator: some View {
        Text("•")
            .font(.polar(9, weight: .bold, relativeTo: .caption2))
            .foregroundStyle(PolarColors.onArtworkSecondary)
            .accessibilityHidden(true)
    }

    private func openDrawer(artURL: String?) {
        let frame = box.frame
        let origin = frame.width > 1
            ? TitleDrawerOrigin(frame: frame, imageURL: artURL, cornerRadius: cornerRadius, box: box)
            : nil
        drawer?.open(card: card, anime: anime, origin: origin)
    }
}

private struct OptionalWidthMeasureModifier: ViewModifier {
    let enabled: Bool
    @Binding var width: CGFloat

    @ViewBuilder
    func body(content: Content) -> some View {
        if enabled {
            content.onGeometryChange(for: CGFloat.self) { $0.size.width } action: { measured in
                if measured > 1, abs(measured - width) > 0.5 {
                    width = measured
                }
            }
        } else {
            content
        }
    }
}

// MARK: - Shared Leaf Views (120Hz Scroll Isolation, My List Leaf Isolation & V2 Skeletons)

/// Isolated leaf backdrop whose offset observes `scrollChrome.washScrollY` without ever
/// invalidating root browse screens or `ArtTintWashView.body` during 120Hz scrolling.
struct ArtTintWashBackdrop: View {
    let scrollChrome: BrowseScrollChromeState
    let tint: ArtTint?
    let reach: CGFloat
    let overscroll: CGFloat

    var body: some View {
        ArtTintWashView(tint: tint, reach: reach, overscroll: overscroll)
            .modifier(ScrollWashOffsetModifier(scrollChrome: scrollChrome, overscroll: overscroll))
            .ignoresSafeArea(edges: [.top, .horizontal])
    }
}

private struct ScrollWashOffsetModifier: ViewModifier {
    let scrollChrome: BrowseScrollChromeState
    let overscroll: CGFloat

    func body(content: Content) -> some View {
        content.offset(y: -overscroll - scrollChrome.washScrollY)
    }
}

private struct BrowseHeaderBackdropOpacityModifier: ViewModifier {
    let scrollChrome: BrowseScrollChromeState
    let minFill: Double

    func body(content: Content) -> some View {
        content.opacity(max(minFill, scrollChrome.headerFill))
    }
}

/// Leaf wrapper isolating `model.isSaved(card.id)` observation so toggling My List
/// never invalidates parent shelf rows or catalog grids.
struct SavedStatePosterCard: View {
    let card: Card
    let model: AppModel
    var showCaption: Bool = true
    var fallbackPosterURL: String? = nil
    var logoURL: String? = nil
    var overlayTitleOnTextlessArt: Bool = false
    var progress: Double? = nil

    var body: some View {
        PosterCard(
            card: card,
            isSaved: model.isSaved(card.id),
            showCaption: showCaption,
            fallbackPosterURL: fallbackPosterURL,
            logoURL: logoURL,
            overlayTitleOnTextlessArt: overlayTitleOnTextlessArt,
            progress: progress
        )
    }
}

/// Leaf "My List" button isolating `model.isSaved(card.id)` out of Hero card bodies.
struct HeroMyListButton: View {
    let card: Card
    let model: AppModel
    let height: CGFloat
    var fixedWidth: CGFloat? = nil
    var maxWidth: CGFloat? = nil
    var useSoftHaptic: Bool = false

    var body: some View {
        let saved = model.isSaved(card.id)
        PolarHeroGlassButton(prominent: false, height: height) {
            if useSoftHaptic {
                PolarHaptics.impact(.soft)
            } else {
                PolarHaptics.impact(.light)
            }
            model.toggleLibrary(card: card)
        } label: {
            Image(systemName: saved ? "checkmark" : "plus")
                .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                .contentTransition(.symbolEffect(.replace))
            Text(PolarL10n.string("apple_browse.myList", defaultValue: "My List"))
                .lineLimit(1)
                .minimumScaleFactor(0.85)
        }
        .frame(width: fixedWidth)
        .frame(maxWidth: maxWidth)
        .accessibilityLabel(
            saved
                ? PolarL10n.format("apple_browse.a11yRemoveFromMyList", defaultValue: "Remove %1$@ from My List", card.name)
                : PolarL10n.format("apple_browse.a11yAddToMyList", defaultValue: "Add %1$@ to My List", card.name)
        )
    }
}

/// Clean V2 reference skeleton for hero stages (sharp 0pt corners, reading-order stagger 0..2).
struct BrowseHeroSkeleton: View {
    let isBillboard: Bool
    let height: CGFloat

    var body: some View {
        if isBillboard {
            let compact = height < 240
            ZStack(alignment: .bottomLeading) {
                Color.clear
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                VStack(alignment: .leading, spacing: compact ? 8 : 14) {
                    PolarSkeleton(cornerRadius: 0, staggerIndex: 0)
                        .frame(maxWidth: compact ? 180 : 260)
                        .frame(height: compact ? 48 : 88)
                    PolarSkeleton(cornerRadius: 0, staggerIndex: 1)
                        .frame(maxWidth: compact ? 210 : 290)
                        .frame(height: compact ? 18 : 24)
                    if !compact {
                        PolarSkeleton(cornerRadius: 0, staggerIndex: 1)
                            .frame(maxWidth: 340)
                            .frame(height: 34)
                    }
                    HStack(spacing: 10) {
                        PolarSkeleton(cornerRadius: 0, staggerIndex: 2)
                            .frame(width: compact ? 132 : 196, height: compact ? 34 : 38)
                        PolarSkeleton(cornerRadius: 0, staggerIndex: 2)
                            .frame(width: compact ? 132 : 196, height: compact ? 34 : 38)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.bottom, compact ? 12 : 18)
            }
            .frame(maxWidth: .infinity)
            .frame(height: height)
            .accessibilityHidden(true)
        } else {
            ZStack(alignment: .bottom) {
                Color.clear
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                VStack(spacing: 14) {
                    PolarSkeleton(cornerRadius: 0, staggerIndex: 0)
                        .frame(maxWidth: 235)
                        .frame(height: 103)
                    PolarSkeleton(cornerRadius: 0, staggerIndex: 1)
                        .frame(maxWidth: 271)
                        .frame(height: 26)
                    PolarSkeleton(cornerRadius: 0, staggerIndex: 2)
                        .frame(width: 88, height: 36)
                        .padding(.top, 10)
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 18)
            }
            .frame(maxWidth: .infinity)
            .frame(height: height)
            .accessibilityHidden(true)
        }
    }
}

/// Clean V2 reference poster skeleton (sharp 0pt corners) matching `PosterCard` geometry and
/// reserving exact caption line heights when `cardStyle.showTitles` / `showDetails` / inline rating
/// are enabled so loaded cards never trigger a vertical layout jump.
struct BrowsePosterCardSkeleton: View {
    let cardStyle: PolarCardStyle
    let width: CGFloat?
    let staggerIndex: Int
    var showCaption: Bool = true

    private var showsTitleLine: Bool {
        showCaption && cardStyle.showTitles
    }

    private var showsDetailLine: Bool {
        showCaption && ((cardStyle.showTitles && cardStyle.showDetails) || (cardStyle.ratingsShown && !cardStyle.ratingOnPoster))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let width {
                PolarSkeleton(cornerRadius: 0, staggerIndex: staggerIndex)
                    .frame(width: width, height: (width * 1.5).rounded())
            } else {
                PolarSkeleton(cornerRadius: 0, staggerIndex: staggerIndex)
                    .aspectRatio(2.0 / 3.0, contentMode: .fit)
            }

            if showsTitleLine || showsDetailLine {
                VStack(alignment: .leading, spacing: 2) {
                    if showsTitleLine {
                        PolarSkeleton(cornerRadius: 0, staggerIndex: staggerIndex)
                            .frame(width: width.map { ($0 * 0.78).rounded() }, height: 12)
                            .frame(maxWidth: width == nil ? .infinity : nil, alignment: .leading)
                            .padding(.trailing, width == nil ? 18 : 0)
                            .frame(height: 15, alignment: .center)
                    }
                    if showsDetailLine {
                        PolarSkeleton(cornerRadius: 0, staggerIndex: staggerIndex)
                            .frame(width: width.map { ($0 * 0.46).rounded() }, height: 10)
                            .frame(maxWidth: width == nil ? .infinity : nil, alignment: .leading)
                            .padding(.trailing, width == nil ? 44 : 0)
                            .frame(height: 13, alignment: .center)
                    }
                }
                .frame(width: width, alignment: .topLeading)
            }
        }
        .accessibilityHidden(true)
    }
}

/// Shared scope key helper & cache-invalidation observer for all in-memory browse session caches.
@MainActor
enum BrowseSessionScope {
    private static var clearObserverInstalled = false
    private static var clearObserverToken: NSObjectProtocol?

    static func installClearCacheObserverIfNeeded() {
        guard !clearObserverInstalled else { return }
        clearObserverInstalled = true
        clearObserverToken = NotificationCenter.default.addObserver(
            forName: AppModel.didClearAllCachesNotification,
            object: nil,
            queue: nil
        ) { _ in
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    clearAll()
                }
            } else {
                Task { @MainActor in
                    clearAll()
                }
            }
        }
    }

    static func clearAll() {
        BrowseShelfSessionCache.clear()
        BrowseHeroSessionCache.clear()
        AnimeHubSessionCache.clear()
    }

    /// Unified browse scope key combining `indexSource`, metadata `settings.language`,
    /// `activeProfileId`, `ViewingLimit.cacheKey`, and `addonsRevision`.
    static func browseScopeKey(model: AppModel) -> String {
        let profileId = model.accountStatus.activeProfileId ?? ""
        let viewingKey = ViewingLimit.active(for: model).cacheKey
        return "\(model.indexSource)|\(model.settings.language)|\(profileId)|\(viewingKey)|\(model.addonsRevision)"
    }
}

/// Lightweight bounded in-memory shelf cache enabling stale-while-revalidate display and avoiding
/// skeleton flash-and-collapse jumps for shelves already known to be empty in the active profile.
@MainActor
enum BrowseShelfSessionCache {
    private static var entries: [String: [Card]] = [:]
    private static var order: [String] = []
    private static let maxEntries = 48

    static func key(shelfKey: String, model: AppModel) -> String {
        "\(shelfKey)|\(BrowseSessionScope.browseScopeKey(model: model))"
    }

    static func cards(for key: String) -> [Card]? {
        BrowseSessionScope.installClearCacheObserverIfNeeded()
        return entries[key]
    }

    static func store(_ cards: [Card], for key: String) {
        BrowseSessionScope.installClearCacheObserverIfNeeded()
        if entries[key] == nil {
            order.append(key)
            if order.count > maxEntries {
                let oldest = order.removeFirst()
                entries.removeValue(forKey: oldest)
            }
        }
        entries[key] = cards
    }

    static func remove(for key: String) {
        entries.removeValue(forKey: key)
        order.removeAll { $0 == key }
    }

    static func clear() {
        entries.removeAll()
        order.removeAll()
    }
}

/// Bounded in-memory cache for Discover/Genre hero cards, ambient tint, and prefetched metadata
/// so first tab visits render warm on frame 0 without flashing a dark skeleton.
@MainActor
enum BrowseHeroSessionCache {
    struct Entry {
        var card: Card
        var tint: ArtTint?
        var meta: Title?
        var ratings: TitleRatings?
    }

    private static var entries: [String: Entry] = [:]
    private static var order: [String] = []
    private static let maxEntries = 16

    static func key(contentType: String, genre: String?, model: AppModel) -> String {
        "\(contentType)|\(genre ?? "")|\(BrowseSessionScope.browseScopeKey(model: model))"
    }

    static func entry(for key: String) -> Entry? {
        BrowseSessionScope.installClearCacheObserverIfNeeded()
        return entries[key]
    }

    static func store(_ entry: Entry, for key: String) {
        BrowseSessionScope.installClearCacheObserverIfNeeded()
        if entries[key] == nil {
            order.append(key)
            if order.count > maxEntries {
                let oldest = order.removeFirst()
                entries.removeValue(forKey: oldest)
            }
        }
        entries[key] = entry
    }

    static func updateTint(_ tint: ArtTint?, for key: String) {
        guard var existing = entries[key] else { return }
        existing.tint = tint
        entries[key] = existing
    }

    static func updateMeta(_ meta: Title?, ratings: TitleRatings?, for key: String) {
        guard var existing = entries[key] else { return }
        if let meta { existing.meta = meta }
        if let ratings { existing.ratings = ratings }
        entries[key] = existing
    }

    static func remove(for key: String) {
        entries.removeValue(forKey: key)
        order.removeAll { $0 == key }
    }

    static func clear() {
        entries.removeAll()
        order.removeAll()
    }
}

/// Bounded in-memory cache for Anime Hub's feed, local today schedule, ambient tint, and hero logos
/// so `Discover → Anime` renders warm on frame 0 without blank gaps, hard snaps, or delayed shelf jumps.
@MainActor
enum AnimeHubSessionCache {
    struct Entry {
        var feed: AnimeHomeFeed
        var todaySchedule: [AnimeCard]
        var tint: ArtTint?
        var logos: [String: String]
    }

    private static var entries: [String: Entry] = [:]
    private static var order: [String] = []
    private static let maxEntries = 4

    static func key(
        model: AppModel,
        dayStart: Date,
        timeZoneID: String,
        effectiveMatureMode: String? = nil
    ) -> String {
        let viewing = ViewingLimit.active(for: model)
        let matureMode = effectiveMatureMode ?? AnimeCatalogHelpers.effectiveMatureMode(
            stored: UserDefaults.standard.string(forKey: AnimeCatalogHelpers.matureContentStorageKey) ?? "show",
            viewingLimit: viewing
        )
        return "\(BrowseSessionScope.browseScopeKey(model: model))|\(model.settings.tmdbAnimeCatalogs)|\(matureMode)|\(Int(dayStart.timeIntervalSince1970))|\(timeZoneID)"
    }

    static func entry(for key: String) -> Entry? {
        BrowseSessionScope.installClearCacheObserverIfNeeded()
        return entries[key]
    }

    static func store(_ entry: Entry, for key: String) {
        BrowseSessionScope.installClearCacheObserverIfNeeded()
        if entries[key] == nil {
            order.append(key)
            if order.count > maxEntries {
                let oldest = order.removeFirst()
                entries.removeValue(forKey: oldest)
            }
        }
        entries[key] = entry
    }

    static func updateTint(_ tint: ArtTint?, for key: String) {
        guard var existing = entries[key] else { return }
        existing.tint = tint
        entries[key] = existing
    }

    static func updateLogos(_ logos: [String: String], for key: String) {
        guard var existing = entries[key] else { return }
        for (k, v) in logos where !v.isEmpty {
            existing.logos[k] = v
        }
        entries[key] = existing
    }

    static func updateTodaySchedule(_ schedule: [AnimeCard], for key: String) {
        guard var existing = entries[key] else { return }
        existing.todaySchedule = schedule
        entries[key] = existing
    }

    static func remove(for key: String) {
        entries.removeValue(forKey: key)
        order.removeAll { $0 == key }
    }

    static func clear() {
        entries.removeAll()
        order.removeAll()
    }
}

// MARK: - Collapsing Browse Header & Scroll Tracker (iOS 17 PreferenceKey Fallback + iOS 18+ ScrollGeometry)

struct BrowseHeaderScrollMetrics: Equatable, Sendable {
    let minY: CGFloat
    let contentHeight: CGFloat
}

struct BrowseHeaderScrollOffsetKey: PreferenceKey {
    static let defaultValue: BrowseHeaderScrollMetrics? = nil
    static func reduce(value: inout BrowseHeaderScrollMetrics?, nextValue: () -> BrowseHeaderScrollMetrics?) {
        if let next = nextValue() {
            value = next
        }
    }
}

private struct BrowseHeaderSafeAreaTopKey: PreferenceKey {
    static let defaultValue: CGFloat? = nil
    static func reduce(value: inout CGFloat?, nextValue: () -> CGFloat?) {
        if let next = nextValue() {
            value = next
        }
    }
}

/// Zero-layout-impact iOS 17 scroll-offset probe mounted inside scroll content (`LazyVStack.background`)
/// so `BrowseHeaderScrollTracker` drives header backdrop fill & collapse on iOS 17. No-op on iOS 18+.
struct BrowseHeaderScrollOffsetProbe: View {
    var body: some View {
        if #available(iOS 18.0, *) {
            EmptyView()
        } else {
            GeometryReader { proxy in
                Color.clear
                    .preference(
                        key: BrowseHeaderScrollOffsetKey.self,
                        value: BrowseHeaderScrollMetrics(
                            minY: proxy.frame(in: .named(BrowseHeaderScrollTracker.coordinateSpaceName)).minY,
                            contentHeight: proxy.size.height
                        )
                    )
            }
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }
}

/// Direction-gated, hysteresis-switched (`44pt`) browse header scroll state machine.
/// Drives `scrollChrome.headerFill` (0→1 over `y = 6..40pt`), `isCollapsed` (44pt scroll delta), and `contentTopInset`
/// without invalidating root browse screen bodies at 120Hz.
/// Uses `onScrollGeometryChange` on iOS 18+ and `PreferenceKey` + `GeometryReader` fallback on iOS 17.
struct BrowseHeaderScrollTracker: ViewModifier {
    static let coordinateSpaceName = "polarBrowseHeaderScroll"

    let scrollChrome: BrowseScrollChromeState
    @Binding var isCollapsed: Bool
    @Binding var contentTopInset: CGFloat
    var headerExpandedHeight: CGFloat = 118
    var disableCollapse: Bool = false
    var onScrollYChange: ((CGFloat) -> Void)? = nil

    @State private var lastScrollY: CGFloat = 0
    @State private var direction: Int = 0 // +1 down, -1 up
    @State private var directionAnchorY: CGFloat = 0
    @State private var legacyBaselineMinY: CGFloat?
    @State private var legacySafeAreaTop: CGFloat = 0
    @State private var legacyViewportHeight: CGFloat = 0

    private struct Metrics: Equatable {
        let scrollY: CGFloat
        let maxScrollY: CGFloat
        let topInset: CGFloat
    }

    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content
                .onScrollGeometryChange(for: Metrics.self) { geo in
                    let scrollY = geo.contentOffset.y + geo.contentInsets.top
                    let maxY = max(0, geo.contentSize.height - geo.containerSize.height + geo.contentInsets.top + geo.contentInsets.bottom)
                    return Metrics(scrollY: scrollY, maxScrollY: maxY, topInset: geo.contentInsets.top)
                } action: { _, m in
                    if abs(m.topInset - contentTopInset) > 0.5 {
                        contentTopInset = m.topInset
                    }
                    applyScrollMetrics(scrollY: m.scrollY, maxScrollY: m.maxScrollY)
                }
                .onChange(of: disableCollapse) { _, disabled in
                    if disabled && isCollapsed {
                        isCollapsed = false
                    }
                }
        } else {
            content
                .coordinateSpace(name: Self.coordinateSpaceName)
                .background {
                    GeometryReader { proxy in
                        Color.clear
                            .preference(key: BrowseHeaderSafeAreaTopKey.self, value: proxy.safeAreaInsets.top)
                            .onAppear {
                                legacyViewportHeight = proxy.size.height
                            }
                            .onChange(of: proxy.size.height) { _, newHeight in
                                legacyViewportHeight = newHeight
                            }
                    }
                    .allowsHitTesting(false)
                }
                .onPreferenceChange(BrowseHeaderSafeAreaTopKey.self) { safeTop in
                    guard let safeTop else { return }
                    let totalInset = safeTop + headerExpandedHeight
                    if abs(totalInset - contentTopInset) > 0.5 {
                        contentTopInset = totalInset
                    }
                    if abs(safeTop - legacySafeAreaTop) > 0.5 {
                        legacySafeAreaTop = safeTop
                        legacyBaselineMinY = nil
                    }
                }
                .onChange(of: headerExpandedHeight) { _, newHeight in
                    legacyBaselineMinY = nil
                    let totalInset = legacySafeAreaTop + newHeight
                    if abs(totalInset - contentTopInset) > 0.5 {
                        contentTopInset = totalInset
                    }
                }
                .onChange(of: disableCollapse) { _, disabled in
                    if disabled && isCollapsed {
                        isCollapsed = false
                    }
                }
                .onPreferenceChange(BrowseHeaderScrollOffsetKey.self) { metrics in
                    guard let metrics else { return }
                    if legacyBaselineMinY == nil {
                        legacyBaselineMinY = metrics.minY
                    }
                    let baseline = legacyBaselineMinY ?? metrics.minY
                    let scrollY = baseline - metrics.minY
                    let maxY = max(0, metrics.contentHeight - max(1, legacyViewportHeight) + headerExpandedHeight)
                    applyScrollMetrics(scrollY: scrollY, maxScrollY: maxY)
                }
        }
    }

    private func applyScrollMetrics(scrollY: CGFloat, maxScrollY: CGFloat) {
        onScrollYChange?(scrollY)

        let nextFill = min(1.0, max(0.0, Double(scrollY - 6) / 34.0))
        let currentFill = scrollChrome.headerFill
        if abs(nextFill - currentFill) > 0.015
            || (nextFill == 0 && currentFill != 0)
            || (nextFill == 1 && currentFill != 1) {
            scrollChrome.headerFill = nextFill
        }

        if disableCollapse {
            if isCollapsed { isCollapsed = false }
            lastScrollY = scrollY
            return
        }

        // Always expand near top and during pull-to-refresh.
        if scrollY <= 12 {
            if isCollapsed { isCollapsed = false }
            direction = 0
            directionAnchorY = max(0, scrollY)
            lastScrollY = scrollY
            return
        }

        // Ignore bottom rubber-band bounce so hitting page bottom never pops header open.
        if scrollY >= maxScrollY - 2 && maxScrollY > 80 {
            lastScrollY = scrollY
            return
        }

        let step = scrollY - lastScrollY
        if step > 0.5 {
            if direction != 1 {
                direction = 1
                directionAnchorY = lastScrollY
            }
            if !isCollapsed, scrollY > 44, (scrollY - directionAnchorY) >= 44 {
                isCollapsed = true
                directionAnchorY = scrollY
            }
        } else if step < -0.5 {
            if direction != -1 {
                direction = -1
                directionAnchorY = lastScrollY
            }
            if isCollapsed, (directionAnchorY - scrollY) >= 44 {
                isCollapsed = false
                directionAnchorY = scrollY
            }
        }
        lastScrollY = scrollY
    }
}

/// Shared collapsing browse header overlay (`118pt` expanded portrait ↔ `52pt` collapsed;
/// `54pt` single-row in phone landscape). Frosted backdrop tints smoothly with the active hero
/// `ArtTint` on scroll (`#20 Sec 2`) and bleeds edge-to-edge across top + horizontal safe areas.
struct PolarCollapsingBrowseHeader<Leading: View, Trailing: View, Pills: View>: View {
    static var expandedHeight: CGFloat { 118 }
    static var collapsedHeight: CGFloat { 52 }
    static var compactLandscapeHeight: CGFloat { 54 }

    let isCollapsed: Bool
    let scrollChrome: BrowseScrollChromeState
    let minBackdropFill: Double
    let tint: ArtTint?
    let singleRow: Bool
    @ViewBuilder let leading: () -> Leading
    @ViewBuilder let trailing: () -> Trailing
    @ViewBuilder let pills: () -> Pills

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @State private var measuredTopRowHeight: CGFloat = 52
    @State private var measuredPillsHeight: CGFloat = 54
    @State private var measuredSingleRowHeight: CGFloat = 54

    init(
        isCollapsed: Bool,
        scrollChrome: BrowseScrollChromeState,
        minBackdropFill: Double = 0,
        tint: ArtTint? = nil,
        singleRow: Bool = false,
        @ViewBuilder leading: @escaping () -> Leading,
        @ViewBuilder trailing: @escaping () -> Trailing,
        @ViewBuilder pills: @escaping () -> Pills
    ) {
        self.isCollapsed = isCollapsed
        self.scrollChrome = scrollChrome
        self.minBackdropFill = minBackdropFill
        self.tint = tint
        self.singleRow = singleRow
        self.leading = leading
        self.trailing = trailing
        self.pills = pills
    }

    private var geometryAnimation: Animation {
        reduceMotion ? PolarMotion.reduced : .spring(duration: 0.60, bounce: 0.0)
    }

    private var pillsOpacityAnimation: Animation {
        if reduceMotion { return PolarMotion.reduced }
        return isCollapsed
            ? .easeOut(duration: 0.18)
            : .easeOut(duration: 0.24).delay(0.06)
    }

    private var activeTopRowHeight: CGFloat {
        max(Self.collapsedHeight, measuredTopRowHeight)
    }

    private var activePillsHeight: CGFloat {
        max(54, measuredPillsHeight)
    }

    private var activeBackdropHeight: CGFloat {
        if singleRow { return max(Self.compactLandscapeHeight, measuredSingleRowHeight) }
        return isCollapsed ? activeTopRowHeight : max(Self.expandedHeight, activeTopRowHeight + activePillsHeight + 12)
    }

    var body: some View {
        let tintFill = tint?.color(for: colorScheme) ?? PolarColors.canvas

        ZStack(alignment: .top) {
            // Art-tinted frosted backdrop (`zIndex 0`) spanning seamlessly behind status bar, Dynamic Island,
            // and landscape horizontal safe areas.
            Color.clear
                .frame(height: activeBackdropHeight)
                .frame(maxWidth: .infinity)
                .background {
                    Group {
                        if reduceTransparency {
                            tintFill
                        } else {
                            ZStack {
                                Rectangle().fill(.ultraThinMaterial)
                                tintFill.opacity(colorScheme == .dark ? 0.78 : 0.84)
                            }
                        }
                    }
                    .animation(reduceMotion ? PolarMotion.reduced : .easeInOut(duration: 0.9), value: tint)
                    .modifier(BrowseHeaderBackdropOpacityModifier(scrollChrome: scrollChrome, minFill: minBackdropFill))
                    .ignoresSafeArea(edges: [.top, .horizontal])
                }
                .animation(geometryAnimation, value: isCollapsed)
                .animation(geometryAnimation, value: singleRow)
                .allowsHitTesting(false)
                .zIndex(0)

            if singleRow {
                // Phone landscape single-row chrome: wordmark + scrollable category pills + monochrome actions.
                HStack(alignment: .center, spacing: 10) {
                    leading()
                        .minimumScaleFactor(0.85)
                    pills()
                        .frame(maxWidth: .infinity, alignment: .leading)
                    trailing()
                        .layoutPriority(1)
                }
                .padding(.leading, 16)
                .padding(.trailing, 10)
                .frame(minHeight: Self.compactLandscapeHeight)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { h in
                    if h > 1, abs(h - measuredSingleRowHeight) > 0.5 {
                        measuredSingleRowHeight = h
                    }
                }
                .zIndex(2)
            } else {
                // Filter pills row (`zIndex 1`): tucks cleanly BEHIND the top row as header collapses,
                // with generous bottom breathing room (`12pt`) below the category chips.
                pills()
                    .frame(minHeight: 54, alignment: .center)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { h in
                        if h > 1, abs(h - measuredPillsHeight) > 0.5 {
                            measuredPillsHeight = h
                        }
                    }
                    .padding(.top, activeTopRowHeight)
                    .padding(.bottom, 12)
                    .offset(y: (isCollapsed && !reduceMotion) ? -activePillsHeight : 0)
                    .scaleEffect((isCollapsed && !reduceMotion) ? 0.85 : 1.0, anchor: .top)
                    .animation(geometryAnimation, value: isCollapsed)
                    .opacity(isCollapsed ? 0 : 1)
                    .animation(pillsOpacityAnimation, value: isCollapsed)
                    .allowsHitTesting(!isCollapsed)
                    .zIndex(1)

                // Top chrome row (`zIndex 2`): wordmark/title + monochrome action glyphs scale 1.0 → 0.93.
                HStack(alignment: .center, spacing: 8) {
                    leading()
                        .scaleEffect((isCollapsed && !reduceMotion) ? 0.93 : 1.0, anchor: .topLeading)
                    Spacer(minLength: 8)
                    trailing()
                        .layoutPriority(1)
                        .scaleEffect((isCollapsed && !reduceMotion) ? 0.93 : 1.0, anchor: .topTrailing)
                }
                .padding(.leading, 16)
                .padding(.trailing, 10)
                .frame(minHeight: Self.collapsedHeight)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { h in
                    if h > 1, abs(h - measuredTopRowHeight) > 0.5 {
                        measuredTopRowHeight = h
                    }
                }
                .animation(geometryAnimation, value: isCollapsed)
                .zIndex(2)
            }
        }
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
    }
}

/// Monochrome `44×44` bare browse header icon button with optional unread/activity dot badge.
struct BrowseHeaderIconButton: View {
    let icon: String
    let label: String
    var badge: Bool = false
    var inToolbar: Bool = false
    let action: () -> Void

    @Environment(\.polarAccent) private var accent
    @Environment(\.layoutDirection) private var layoutDirection

    var body: some View {
        let dotOffsetX: CGFloat = (layoutDirection == .rightToLeft ? 1 : -1) * (inToolbar ? 3 : 9)
        Button(action: action) {
            ZStack(alignment: .topTrailing) {
                Image(systemName: icon)
                    .font(.polar(inToolbar ? 18 : 21, weight: .regular, relativeTo: .title3))
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: inToolbar ? 32 : 44, height: inToolbar ? 32 : 44)
                    .contentShape(Rectangle())
                if badge {
                    Circle()
                        .fill(accent)
                        .frame(width: 7, height: 7)
                        .offset(x: dotOffsetX, y: inToolbar ? 4 : 10)
                        .accessibilityHidden(true)
                }
            }
        }
        .buttonStyle(PolarIconPressStyle())
        .accessibilityLabel(label)
    }
}

/// Trailing browse-header profile avatar (`ProfileAvatarView`, `28×28`, `r6` continuous corners
/// inside a bare `44×44` HIG hit target) opening Profiles & Settings (replacing the generic gear icon per `#28 #2`, `#94 P1 #4`).
struct BrowseHeaderProfileButton: View {
    @Bindable var model: AppModel
    var inToolbar: Bool = false

    @Environment(\.layoutDirection) private var layoutDirection

    private var accessibilityText: String {
        if let profile = model.activeProfile, !profile.name.isEmpty {
            return PolarL10n.format(
                "apple_browse.a11yProfileAndSettingsNamed",
                defaultValue: "%1$@, Profile and Settings",
                profile.name
            )
        }
        return PolarL10n.string("apple_browse.a11yProfileAndSettings", defaultValue: "Profile and Settings")
    }

    var body: some View {
        Button {
            PolarHaptics.selection()
            model.showingProfileSwitcher = true
        } label: {
            avatarHitTarget
        }
        .buttonStyle(PolarIconPressStyle())
        .accessibilityLabel(accessibilityText)
        .accessibilityIdentifier("nav.settings")
    }

    private var avatarHitTarget: some View {
        let active = model.activeProfile
        let dotOffsetX: CGFloat = (layoutDirection == .rightToLeft ? 1 : -1) * (inToolbar ? 1 : 6)
        return ZStack(alignment: .topTrailing) {
            ProfileAvatarView(
                avatarID: active?.avatar,
                name: active?.name ?? L10n.Account.guestMode,
                size: 28,
                showBorder: false,
                cornerRadius: 6
            )
            .polarProfileAvatarAnchor(for: .home)
            .frame(width: inToolbar ? 32 : 44, height: inToolbar ? 32 : 44)
            .contentShape(Rectangle())

            if model.accountStatus.hasUnopenedSecrets {
                Circle()
                    .fill(PolarColors.warning)
                    .frame(width: 7, height: 7)
                    .offset(x: dotOffsetX, y: inToolbar ? 1 : 6)
                    .accessibilityHidden(true)
            }
        }
    }
}

/// Backward-compatible alias delegating directly to `PolarKit.PolarGlassChip`.
struct GlassChip<Label: View>: View {
    let active: Bool
    var square: Bool = false
    var glass: (String, Namespace.ID)? = nil
    let action: () -> Void
    @ViewBuilder let label: () -> Label

    var body: some View {
        PolarGlassChip(active: active, square: square, glassID: glass, action: action, label: label)
    }
}

/// Backward-compatible alias delegating directly to `PolarKit.PolarGlassChipGroup`.
struct GlassChipGroup<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        PolarGlassChipGroup(content: content)
    }
}

// MARK: - Full-Screen Categories Glass Overlay (Light & Dark Mode Adaptive + Tap-to-Dismiss + Esc)

struct CategoriesGlassOverlay: View {
    let title: String
    let genres: [String]
    let selected: String?
    let onPick: (String?) -> Void
    let onClose: () -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @State private var pickCount = 0

    private var isCompactHeight: Bool {
        verticalSizeClass == .compact
    }

    var body: some View {
        GeometryReader { proxy in
            ZStack {
                backdropView
                    .ignoresSafeArea()
                    .onTapGesture(perform: onClose)

                ScrollView(showsIndicators: false) {
                    if isCompactHeight {
                        VStack(spacing: 12) {
                            HStack {
                                Text(title)
                                    .polarText(.micro)
                                    .foregroundStyle(PolarColors.inkTertiary)
                                Spacer()
                                Button(action: onClose) {
                                    Image(systemName: "xmark")
                                        .font(.polar(15, weight: .semibold, relativeTo: .callout))
                                        .foregroundStyle(PolarColors.pillInk)
                                        .frame(width: 36, height: 36)
                                        .background(PolarColors.pillLight, in: Circle())
                                }
                                .buttonStyle(PolarPressStyle())
                                .accessibilityLabel(PolarL10n.string("apple_browse.closeCategories", defaultValue: "Close Categories"))
                            }
                            .padding(.horizontal, 20)

                            LazyVGrid(
                                columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)],
                                spacing: 4
                            ) {
                                categoryButton(
                                    PolarL10n.string("apple_browse.allCategories", defaultValue: "All Categories"),
                                    isSelected: selected == nil
                                ) {
                                    pickCount += 1
                                    onPick(nil)
                                }
                                ForEach(genres, id: \.self) { genre in
                                    categoryButton(PolarCatalogL10n.genreLabel(genre), isSelected: selected == genre) {
                                        pickCount += 1
                                        onPick(genre)
                                    }
                                }
                            }
                            .padding(.horizontal, 20)
                        }
                        .frame(maxWidth: .infinity, minHeight: max(0, proxy.size.height - 32), alignment: .top)
                        .padding(.top, 14)
                        .padding(.bottom, 20)
                        .contentShape(Rectangle())
                        .onTapGesture(perform: onClose)
                    } else {
                        VStack(spacing: 4) {
                            Text(title)
                                .polarText(.micro)
                                .foregroundStyle(PolarColors.inkTertiary)
                                .padding(.bottom, 10)

                            categoryButton(
                                PolarL10n.string("apple_browse.allCategories", defaultValue: "All Categories"),
                                isSelected: selected == nil
                            ) {
                                pickCount += 1
                                onPick(nil)
                            }
                            ForEach(genres, id: \.self) { genre in
                                categoryButton(PolarCatalogL10n.genreLabel(genre), isSelected: selected == genre) {
                                    pickCount += 1
                                    onPick(genre)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, minHeight: max(0, proxy.size.height - 140), alignment: .top)
                        .padding(.top, 32)
                        .padding(.bottom, 140)
                        .contentShape(Rectangle())
                        .onTapGesture(perform: onClose)
                    }
                }
                .polarImmediateScrollTouches()
                .mask {
                    if isCompactHeight {
                        Color.black
                    } else {
                        VStack(spacing: 0) {
                            Color.black
                            LinearGradient(
                                stops: [
                                    .init(color: .black, location: 0.0),
                                    .init(color: .black.opacity(0.65), location: 0.27),
                                    .init(color: .clear, location: 0.42),
                                    .init(color: .clear, location: 1.0),
                                ],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                            .frame(height: 132)
                        }
                    }
                }

                // Hardware keyboard Escape closes the categories overlay on iPadOS.
                Button("") {
                    onClose()
                }
                .keyboardShortcut(.escape, modifiers: [])
                .frame(width: 0, height: 0)
                .opacity(0.001)
                .accessibilityHidden(true)
            }
            .overlay(alignment: .bottom) {
                if !isCompactHeight {
                    VStack(spacing: 0) {
                        Button(action: onClose) {
                            Image(systemName: "xmark")
                                .font(.polar(22, weight: .semibold, relativeTo: .title3))
                                .foregroundStyle(PolarColors.pillInk)
                                .frame(width: 58, height: 58)
                                .background(PolarColors.pillLight, in: Circle())
                                .shadow(color: .black.opacity(colorScheme == .dark ? 0.35 : 0.16), radius: 14, y: 6)
                        }
                        .buttonStyle(PolarPressStyle())
                        .padding(.top, 38)
                        .padding(.bottom, 16)
                        .accessibilityLabel(PolarL10n.string("apple_browse.closeCategories", defaultValue: "Close Categories"))
                    }
                    .frame(maxWidth: .infinity)
                    .background(
                        LinearGradient(
                            stops: [
                                .init(color: PolarColors.sheet.opacity(0), location: 0.0),
                                .init(color: PolarColors.sheet.opacity(colorScheme == .dark ? 0.78 : 0.84), location: 0.38),
                                .init(color: PolarColors.sheet.opacity(colorScheme == .dark ? 0.96 : 0.98), location: 0.78),
                                .init(color: PolarColors.sheet.opacity(1.0), location: 1.0),
                            ],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                        .ignoresSafeArea(edges: [.bottom, .horizontal])
                    )
                    .contentShape(Rectangle())
                    .onTapGesture(perform: onClose)
                }
            }
        }
        .accessibilityAddTraits(.isModal)
        .sensoryFeedback(.selection, trigger: pickCount)
    }

    @ViewBuilder
    private var backdropView: some View {
        if reduceTransparency {
            PolarColors.sheet
        } else {
            Rectangle()
                .fill(.ultraThinMaterial)
                .overlay(PolarColors.sheet.opacity(colorScheme == .dark ? 0.82 : 0.86))
        }
    }

    private func categoryButton(_ label: String, isSelected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Text(label)
                    .font(.polar(isSelected ? 24 : 19, weight: isSelected ? .bold : .medium, relativeTo: .title3))
                    .foregroundStyle(isSelected ? PolarColors.ink : PolarColors.inkSecondary)
                if isSelected {
                    Image(systemName: "checkmark")
                        .font(.polar(16, weight: .bold, relativeTo: .headline))
                        .foregroundStyle(PolarColors.ink)
                }
            }
            .padding(.vertical, 11)
            .padding(.horizontal, 24)
            .frame(minHeight: 44)
        }
        .buttonStyle(PolarPressStyle())
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }
}

// MARK: - Home Shelf Row

struct HomeShelfRow: View {
    let shelf: Shelf
    @Bindable var model: AppModel
    let refreshNonce: Int
    var showSeeAll: Bool = true
    var excludeIds: Set<String> = []
    var staggerOffset: Int = 3
    var onQuickPlay: ((Card) -> Void)? = nil

    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarL10n) private var polarL10n

    @State private var cards: [Card] = []
    @State private var loaded = false
    @State private var loadedScopeKey = ""
    @State private var loadError: String?
    @State private var retryNonce = 0

    private var isRegular: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var gutter: CGFloat {
        isRegular ? 26 : 12
    }

    private var itemGap: CGFloat {
        isRegular ? 16 : 8
    }

    /// Honors user's Small/Standard/Large card size on compact (`94/110/132`) and scales around `164pt` on iPad `.regular`.
    private var effectivePosterWidth: CGFloat {
        guard isRegular else { return cardStyle.posterWidth }
        if cardStyle.posterWidth <= 96 { return 144 }
        if cardStyle.posterWidth >= 130 { return 188 }
        return 164
    }

    private var effectiveLandscapeWidth: CGFloat {
        isRegular ? 300 : 236
    }

    private var cacheKey: String {
        BrowseShelfSessionCache.key(shelfKey: shelf.key, model: model)
    }

    var body: some View {
        let posterWidth = effectivePosterWidth
        let landscapeWidth = effectiveLandscapeWidth
        let key = cacheKey
        let stateMatchesScope = loaded && loadedScopeKey == key
        let cached = stateMatchesScope ? nil : BrowseShelfSessionCache.cards(for: key)
        let effectiveLoaded = stateMatchesScope || cached != nil
        let activeError = loadedScopeKey == key ? loadError : nil
        let rawSource = stateMatchesScope ? cards : (cached ?? [])
        let sourceCards: [Card] = {
            guard !excludeIds.isEmpty else { return rawSource }
            let filtered = rawSource.filter { !excludeIds.contains($0.id) }
            return filtered.isEmpty ? rawSource : filtered
        }()

        Group {
            if !effectiveLoaded || !sourceCards.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    shelfHeader
                        .padding(.horizontal, gutter)

                    ZStack(alignment: .topLeading) {
                        if !effectiveLoaded && activeError != nil {
                            HStack(spacing: 12) {
                                Image(systemName: "wifi.exclamationmark")
                                    .font(.polar(16, weight: .semibold, relativeTo: .callout))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .accessibilityHidden(true)
                                Text(PolarL10n.string("apple_browse.shelfLoadFailed", defaultValue: "Couldn't load this shelf."))
                                    .polarText(.caption)
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .lineLimit(2)
                                Spacer(minLength: 8)
                                Button(PolarL10n.string("apple_browse.tryAgain", defaultValue: "Try Again")) {
                                    loadError = nil
                                    retryNonce += 1
                                }
                                .buttonStyle(PolarGlassButtonStyle())
                            }
                            .padding(12)
                            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                            )
                            .padding(.horizontal, gutter)
                            .transition(.opacity)
                        } else if !effectiveLoaded {
                            ScrollView(.horizontal, showsIndicators: false) {
                                HStack(alignment: .top, spacing: itemGap) {
                                    ForEach(0..<5, id: \.self) { idx in
                                        if shelf.shape == .landscape {
                                            PolarSkeleton(cornerRadius: 0, staggerIndex: staggerOffset + idx)
                                                .frame(
                                                    width: landscapeWidth,
                                                    height: (landscapeWidth * 9.0 / 16.0).rounded()
                                                )
                                        } else {
                                            BrowsePosterCardSkeleton(
                                                cardStyle: cardStyle,
                                                width: posterWidth,
                                                staggerIndex: staggerOffset + idx
                                            )
                                        }
                                    }
                                }
                                .padding(.horizontal, gutter)
                            }
                            .scrollDisabled(true)
                            .id(polarL10n.layoutDirection)
                            .transition(.opacity)
                        } else {
                            ScrollView(.horizontal, showsIndicators: false) {
                                LazyHStack(alignment: .top, spacing: itemGap) {
                                    ForEach(sourceCards, id: \.id) { card in
                                        TitleDrawerButton(
                                            card: card,
                                            imageURL: shelf.shape == .landscape ? (card.background ?? card.poster) : (card.poster ?? card.background),
                                            cornerRadius: shelf.shape == .landscape ? PolarRadii.card : PolarRadii.poster
                                        ) {
                                            if shelf.shape == .landscape {
                                                LandscapeCard(
                                                    title: card.name,
                                                    subtitle: card.releaseInfo,
                                                    imageURL: card.background ?? card.poster,
                                                    logoURL: card.logo,
                                                    rating: card.rating
                                                )
                                                .frame(width: landscapeWidth)
                                            } else {
                                                SavedStatePosterCard(
                                                    card: card,
                                                    model: model
                                                )
                                                .frame(width: posterWidth)
                                            }
                                        }
                                        .contextMenu {
                                            CardContextMenu(
                                                card: card,
                                                model: model,
                                                onQuickPlay: onQuickPlay.map { cb in { cb(card) } }
                                            )
                                        }
                                    }
                                }
                                .padding(.horizontal, gutter)
                            }
                            .polarImmediateScrollTouches()
                            .id(polarL10n.layoutDirection)
                            .transition(.opacity)
                        }
                    }
                    .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: effectiveLoaded)
                    .animation(PolarMotion.adaptive(PolarMotion.ui, reduced: reduceMotion), value: activeError != nil)
                }
                .transition(.opacity)
            }
        }
        .task(id: "\(model.client != nil)|\(cacheKey)|\(refreshNonce)|\(retryNonce)") {
            let key = cacheKey
            if loadedScopeKey != key {
                cards = []
                loaded = false
                loadError = nil
                loadedScopeKey = key
            }
            if let existing = BrowseShelfSessionCache.cards(for: key), !loaded {
                cards = existing
                loaded = true
                loadError = nil
            }
            guard let client = model.client else { return }
            let viewing = ViewingLimit.active(for: model)
            let fetchedAllowed: [Card]
            do {
                let fetched: [Card]
                switch shelf.kind {
                case .catalog:
                    fetched = try await client.catalog(
                        kind: shelf.contentType,
                        id: shelf.catalogId,
                        skip: 0,
                        genre: shelf.genre
                    )
                case .because:
                    if let seedId = shelf.seedId {
                        fetched = try await client.recommend(kind: shelf.contentType, id: seedId)
                    } else {
                        fetched = []
                    }
                }
                guard !Task.isCancelled else { return }
                var seen = Set<String>()
                let deduped = fetched.filter { ($0.poster != nil || $0.background != nil) && seen.insert($0.id).inserted }
                fetchedAllowed = await ViewingLimitCertificationResolver.shared.filterCards(deduped, limit: viewing, client: client)
                guard !Task.isCancelled else { return }
            } catch {
                guard !Task.isCancelled else { return }
                // Never poison BrowseShelfSessionCache with [] on network failure:
                // keep existing valid same-scope cards on refresh failure, or offer Retry if unloaded.
                if !loaded {
                    withAnimation(PolarMotion.adaptive(PolarMotion.ui, reduced: reduceMotion)) {
                        loadError = error.localizedDescription
                    }
                }
                return
            }
            guard !Task.isCancelled else { return }
            BrowseShelfSessionCache.store(fetchedAllowed, for: key)
            let artURLs = fetchedAllowed.prefix(10).compactMap {
                shelf.shape == .landscape ? ($0.background ?? $0.poster) : ($0.poster ?? $0.background)
            }
            if !artURLs.isEmpty {
                await ImagePipeline.shared.prefetch(urls: artURLs, maxPixelSize: 640)
            }
            if shelf.shape == .landscape {
                let logoURLs = fetchedAllowed.prefix(8).compactMap { ($0.logo?.isEmpty == false) ? $0.logo : nil }
                if !logoURLs.isEmpty {
                    await ImagePipeline.shared.prefetch(urls: logoURLs, maxPixelSize: 640)
                }
            }
            guard !Task.isCancelled else { return }
            let anim = fetchedAllowed.isEmpty
                ? PolarMotion.adaptive(PolarMotion.ui, reduced: reduceMotion)
                : PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion)
            withAnimation(anim) {
                cards = fetchedAllowed
                loaded = true
                loadError = nil
            }
        }
    }

    /// 20pt Bold section heading; when navigable (`showSeeAll && .catalog`), the title itself is a 44pt button
    /// with an inline chevron at `ink 0.50` (matching `PolarSectionHeader` and dropping separate `"See All"` text).
    @ViewBuilder
    private var shelfHeader: some View {
        let shelfTitle = PolarCatalogL10n.shelfTitle(shelf)
        if showSeeAll, shelf.kind == .catalog {
            HStack(alignment: .firstTextBaseline, spacing: PolarSpacing.xs) {
                NavigationLink(
                    value: CatalogDestination(
                        title: shelf.title,
                        contentType: shelf.contentType,
                        catalogId: shelf.catalogId,
                        genre: shelf.genre
                    )
                ) {
                    HStack(alignment: .firstTextBaseline, spacing: 7) {
                        Text(shelfTitle)
                            .polarText(.section)
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        Image(systemName: "chevron.forward")
                            .font(.polar(14, weight: .bold, relativeTo: .subheadline))
                            .foregroundStyle(PolarColors.ink.opacity(0.50))
                            .accessibilityHidden(true)
                    }
                    .frame(minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(PolarPressStyle(scale: 0.98, pressedOpacity: 0.78))
                .accessibilityAddTraits(.isHeader)
                .accessibilityLabel(shelfTitle)
                .accessibilityHint(
                    PolarL10n.format("apple_browse.a11yShowsAll", defaultValue: "Shows all %1$@", shelfTitle)
                )

                Spacer(minLength: PolarSpacing.xs)
            }
        } else {
            PolarSectionHeader(shelfTitle)
        }
    }
}

// MARK: - Shared Card Context Menu

/// Shared native context menu for poster, landscape, hero, and Continue Watching cards.
/// Exact order: `Play/Resume · My List · Watched · Add to Playlist… · Go to Show · Share (text-only) · divider · Remove from CW (destructive)`.
struct CardContextMenu: View {
    let card: Card
    @Bindable var model: AppModel
    var resume: Resume? = nil
    var onQuickPlay: (() -> Void)? = nil
    var anime: AnimeCard? = nil
    var showRemoveFromCW: Bool? = nil
    var showWatchedAction: Bool = true
    var onAddToPlaylist: (() -> Void)? = nil
    var onAction: (() -> Void)? = nil

    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarToast) private var polarToast
    @Environment(\.polarWatchedThreshold) private var watchedThreshold

    private var isWatched: Bool {
        if let resume {
            return resume.duration > 0 && resume.progressFraction >= watchedThreshold
        }
        if card.kind == "movie" {
            guard model.watchHistoryMetaIDs.contains(card.id) else { return false }
            return model.watchHistory.contains { entry in
                entry.metaId == card.id
                    && entry.duration > 0
                    && entry.progressFraction >= watchedThreshold
            }
        }
        return false
    }

    private var shouldShowRemoveFromCW: Bool {
        if let showRemoveFromCW { return showRemoveFromCW }
        guard let resume else { return false }
        return !isWatched && resume.position > 0
    }

    private var shareText: String {
        if let year = card.releaseInfo?.trimmingCharacters(in: .whitespacesAndNewlines), !year.isEmpty {
            return "\(card.name) (\(year))"
        }
        return card.name
    }

    var body: some View {
        let saved = model.isSaved(card.id)
        let resumable = resume != nil || model.continueWatchingMetaIDs.contains(card.id)

        // 1. Play / Resume
        if let onQuickPlay {
            Button {
                onAction?()
                onQuickPlay()
            } label: {
                Label(resumable ? L10n.Detail.resume : L10n.Detail.play, systemImage: "play.fill")
            }
        }

        // 2. My List
        Button(role: saved ? .destructive : nil) {
            onAction?()
            model.toggleLibrary(card: card)
        } label: {
            Label(
                saved
                    ? PolarL10n.string("apple_browse.removeFromMyList", defaultValue: "Remove from My List")
                    : PolarL10n.string("apple_browse.addToMyList", defaultValue: "Add to My List"),
                systemImage: saved ? "minus.circle" : "plus.circle"
            )
        }

        // 3. Watched / Unwatched (strictly checked against watchedThreshold; Undo toast on CW & movie toggles)
        if showWatchedAction {
            if let resume {
                if isWatched {
                    Button {
                        onAction?()
                        let snapshot = [resume]
                        model.markUnwatched(videoId: resume.videoId)
                        polarToast?.showUndo(
                            PolarL10n.string("apple_browse.markedAsUnwatched", defaultValue: "Marked as Unwatched")
                        ) {
                            model.restoreResumes(snapshot)
                        }
                    } label: {
                        Label(L10n.Detail.markUnwatched, systemImage: "arrow.uturn.backward.circle")
                    }
                } else {
                    Button {
                        onAction?()
                        let snapshot = [resume]
                        model.markWatched(resume: resume)
                        polarToast?.showUndo(
                            PolarL10n.string("apple_browse.markedAsWatched", defaultValue: "Marked as Watched")
                        ) {
                            model.restoreResumes(snapshot)
                        }
                    } label: {
                        Label(L10n.Detail.markWatched, systemImage: "checkmark.circle")
                    }
                }
            } else if card.kind == "movie" {
                let watched = isWatched
                Button {
                    onAction?()
                    if watched {
                        let prior = model.watchHistory.first { entry in
                            entry.metaId == card.id && entry.duration > 0 && entry.progressFraction >= watchedThreshold
                        }
                        model.markUnwatched(videoId: prior?.videoId ?? card.id)
                        if let prior {
                            polarToast?.showUndo(
                                PolarL10n.string("apple_browse.markedAsUnwatched", defaultValue: "Marked as Unwatched")
                            ) {
                                model.restoreResumes([prior])
                            }
                        }
                    } else {
                        let priorInProgress = model.continueWatching.first { $0.metaId == card.id }
                        let targetVideoId = priorInProgress?.videoId ?? card.id
                        let dur = (priorInProgress?.duration ?? 0) > 0 ? priorInProgress!.duration : 5400
                        let entry = Resume(
                            metaId: card.id,
                            videoId: targetVideoId,
                            kind: card.kind,
                            name: card.name,
                            poster: card.poster,
                            background: card.background,
                            season: nil,
                            episode: nil,
                            episodeTitle: nil,
                            position: dur,
                            duration: dur,
                            streamJson: priorInProgress?.streamJson ?? "{}",
                            updatedAt: UInt64(Date().timeIntervalSince1970 * 1000)
                        )
                        model.markWatched(resume: entry)
                        polarToast?.showUndo(
                            PolarL10n.string("apple_browse.markedAsWatched", defaultValue: "Marked as Watched")
                        ) {
                            if let priorInProgress {
                                model.restoreResumes([priorInProgress])
                            } else {
                                model.markUnwatched(videoId: targetVideoId)
                            }
                        }
                    }
                } label: {
                    Label(
                        watched ? L10n.Detail.markUnwatched : L10n.Detail.markWatched,
                        systemImage: watched ? "arrow.uturn.backward.circle" : "checkmark.circle"
                    )
                }
            }
        }

        // 4. Add to Playlist… (deduplicated: external sheet callback OR inline playlist checklist submenu)
        if let onAddToPlaylist {
            Button {
                onAction?()
                onAddToPlaylist()
            } label: {
                Label(PolarL10n.string("apple_browse.addToPlaylist", defaultValue: "Add to Playlist…"), systemImage: "text.badge.plus")
            }
        } else if !model.playlists.isEmpty {
            Menu {
                ForEach(model.playlists, id: \.id) { playlist in
                    let included = playlist.items.contains { $0.id == card.id }
                    Button {
                        onAction?()
                        try? model.togglePlaylistMembership(playlistId: playlist.id, card: card)
                    } label: {
                        if included {
                            Label(playlist.name, systemImage: "checkmark")
                        } else {
                            Text(playlist.name)
                        }
                    }
                }
            } label: {
                Label(PolarL10n.string("apple_browse.addToPlaylist", defaultValue: "Add to Playlist…"), systemImage: "text.badge.plus")
            }
        }

        // 5. Go to Show / Go to Movie
        if let drawer {
            Button {
                onAction?()
                drawer.open(
                    card: card,
                    anime: anime,
                    initialSeason: resume?.season.map(Int.init),
                    initialEpisode: resume?.episode.map(Int.init),
                    initialVideoId: resume?.videoId
                )
            } label: {
                Label(
                    card.kind == "series"
                        ? PolarL10n.string("apple_browse.goToShow", defaultValue: "Go to Show")
                        : PolarL10n.string("apple_browse.goToMovie", defaultValue: "Go to Movie"),
                    systemImage: "info.circle"
                )
            }
        }

        // 6. Share (text-only title & year — never URLs or source links)
        ShareLink(item: shareText) {
            Label(PolarL10n.string("apple_browse.share", defaultValue: "Share"), systemImage: "square.and.arrow.up")
        }

        // 7. Divider + Remove from Continue Watching (destructive, single videoId + Undo toast)
        if let resume, shouldShowRemoveFromCW {
            Divider()
            Button(role: .destructive) {
                onAction?()
                let snapshot = model.removeFromContinueWatching(videoId: resume.videoId, metaId: resume.metaId)
                let restore = snapshot.isEmpty ? [resume] : snapshot
                polarToast?.showUndo(
                    PolarL10n.string("apple_browse.removedFromContinueWatching", defaultValue: "Removed from Continue Watching")
                ) {
                    model.restoreResumes(restore)
                }
            } label: {
                Label(
                    PolarL10n.string("apple_browse.removeFromContinueWatching", defaultValue: "Remove from Continue Watching"),
                    systemImage: "xmark.circle"
                )
            }
        }
    }
}
