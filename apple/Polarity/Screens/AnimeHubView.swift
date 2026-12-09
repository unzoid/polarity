import PolarKit
import SwiftUI

/// Selected inline Anime Hub category (AniList Genre or Theme tag).
enum AnimeCategory: Equatable, Hashable {
    case genre(String)
    case tag(String)

    @MainActor
    var label: String {
        switch self {
        case .genre(let value): AnimeCatalogHelpers.genreLabel(value)
        case .tag(let value): AnimeCatalogHelpers.tagLabel(value)
        }
    }

    var isGenre: Bool {
        if case .genre = self { return true }
        return false
    }

    var isTag: Bool {
        if case .tag = self { return true }
        return false
    }

    var genreParam: String {
        if case .genre(let value) = self { return value }
        return ""
    }

    var tagParam: String {
        if case .tag(let value) = self { return value }
        return ""
    }

    var queryKey: String {
        switch self {
        case .genre(let value): "genre:\(value)"
        case .tag(let value): "tag:\(value)"
        }
    }
}

/// Show-first Anime Hub backed by `PolarClient.animeHome` (batched AniList GraphQL + local Fribb mapping),
/// unified collapsing browse header on iPhone & native `.sidebarAdaptable` toolbar on iPad,
/// r16 portrait hero (phone) / 2.353 r12 widescreen billboard hero (iPad & landscape),
/// ambient `ArtTintWashView`, Airing Today schedule, single-menu seasonal explorer,
/// and Home-style Liquid Glass inline Categories with Search & Filters.
struct AnimeHubView: View {
    enum SeasonalMode: String, CaseIterable, Identifiable {
        case current = "This Season"
        case upcoming = "Next Season"
        case archive = "Archive"

        var id: String { rawValue }
    }

    struct BrowseDestination: Hashable, Identifiable {
        let id: String
        let title: String
        var genre: String = ""
        var tag: String = ""
        var format: String = ""
        var status: String = ""
        var season: String = ""
        var year: Int = 0
        var sort: String = "POPULARITY_DESC"
    }

    @Bindable var model: AppModel
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.polarToast) private var polarToast
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarAccentHex) private var accentHex

    @AppStorage("polarity.prefs.animeTitles") private var animeTitles = "english"
    @AppStorage("polarity.prefs.animeScoreFormat") private var animeScoreFormat = "ten"
    @AppStorage("polarity.prefs.animeCardCountdown") private var animeCardCountdown = true
    @AppStorage(AnimeCatalogHelpers.matureContentStorageKey) private var matureContent = "show"

    @State private var feed: AnimeHomeFeed?
    @State private var todaySchedule: [AnimeCard] = []
    @State private var loading = true
    @State private var errorMessage: String?
    @State private var loadedScopeKey = ""
    @State private var loadedTaskKey = ""
    @State private var homeLoadToken = 0
    @State private var todayScheduleTask: Task<Void, Never>?
    @State private var currentDayStart: Date = Calendar.current.startOfDay(for: .now)
    @State private var timeZoneID: String = TimeZone.current.identifier

    // Collapsing header, Liquid Glass chip morphing & layout geometry
    @Namespace private var chipGlass
    @State private var pageWidth: CGFloat = 393
    @State private var pageHeight: CGFloat = 852
    @State private var topInset: CGFloat = 177
    @State private var washScrollY: CGFloat = 0
    @State private var headerFill: Double = 0
    @State private var isHeaderCollapsed = false
    @State private var scrollToTopNonce = 0

    // Hero carousel + ambient tint + lazy title logos + quick play
    @State private var selectedHeroIndex = 0
    @State private var heroSwipeHapticNonce = 0
    @State private var suppressNextHeroHaptic = false
    @State private var activeTint: ArtTint?
    @State private var heroLogos: [String: String] = [:]
    @State private var quickPlayingId: String?
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false

    // Inline Category mode (Home-style Categories + inline Search & Filters)
    @State private var activeCategory: AnimeCategory?
    @State private var showingCategoriesOverlay = false
    @State private var showingCategorySearch = false
    @State private var categorySearchText = ""
    @FocusState private var categorySearchFocused: Bool
    @State private var showingCategoryFiltersSheet = false

    @State private var categoryExtraGenre = ""
    @State private var categoryExtraTag = ""
    @State private var categoryFormat = ""
    @State private var categoryStatus = ""
    @State private var categorySeason = ""
    @State private var categoryYear = 0
    @State private var categorySort = "POPULARITY_DESC"

    @State private var categoryPopularItems: [AnimeCard] = []
    @State private var categoryPopularHasNextPage = false
    @State private var categoryTopRatedItems: [AnimeCard] = []
    @State private var categoryAiringItems: [AnimeCard] = []
    @State private var categoryShowcaseLoading = false
    @State private var categoryShowcaseError: String?
    @State private var categoryShowcaseToken = 0

    @State private var categoryGridItems: [AnimeCard] = []
    @State private var categoryGridPage: UInt32 = 1
    @State private var categoryGridHasNextPage = false
    @State private var categoryGridLoading = false
    @State private var categoryGridLoadingMore = false
    @State private var categoryGridError: String?
    @State private var categoryGridPaginationError: String?
    @State private var categoryGridToken = 0

    // Navigation & sheets
    @State private var showingSchedule = false
    @State private var showingBrowse = false
    @State private var selectedBrowse: BrowseDestination?
    @State private var showingArchiveSheet = false
    @State private var showingTrackers = false

    // Seasonal Explorer (Current / Next / Archive)
    @State private var seasonalMode: SeasonalMode = .current
    @State private var archiveSeason: AnimeSeasonOption
    @State private var archiveYear: Int
    @State private var archiveItems: [AnimeCard] = []
    @State private var archiveLoading = false
    @State private var archiveError: String?
    @State private var archiveRequestToken = 0

    init(model: AppModel) {
        self.model = model
        let now = AnimeSeasonOption.current()
        let prev = AnimeSeasonOption.previous(from: now.season, year: now.year)
        _archiveSeason = State(initialValue: prev.season)
        _archiveYear = State(initialValue: prev.year)
    }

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

    private var horizontalGutter: CGFloat {
        isRegular ? 26 : PolarSpacing.sm
    }

    private var shelfGap: CGFloat {
        isRegular ? 16 : PolarSpacing.xs
    }

    private var shelfPosterWidth: CGFloat {
        isRegular
            ? max(140, (cardStyle.posterWidth * (164.0 / 110.0)).rounded())
            : cardStyle.posterWidth
    }

    private var airingCardWidth: CGFloat {
        isRegular ? 290 : 244
    }

    /// Portrait `345:498` phone hero height, or widescreen `2.353` billboard height on iPad & landscape.
    private var heroHeight: CGFloat {
        if usesBillboardHero {
            let contentWidth = max(320, pageWidth - (horizontalGutter * 2))
            let aspectHeight = (contentWidth / 2.353).rounded()
            if isRegular {
                let maxByViewport = (pageHeight * 0.60).rounded()
                return min(max(330, aspectHeight), max(330, maxByViewport))
            } else {
                let landscapeCap = min(226, max(176, (pageHeight - 104).rounded()))
                return min(max(176, aspectHeight), landscapeCap)
            }
        }
        let width = min(pageWidth, 560) - 48
        let portrait = (width * 498 / 345).rounded()
        let maxByViewport = (pageHeight * 0.72).rounded()
        return min(max(300, portrait), max(280, maxByViewport))
    }

    private var effectiveMatureMode: String {
        AnimeCatalogHelpers.effectiveMatureMode(
            stored: matureContent,
            viewingLimit: ViewingLimit.active(for: model)
        )
    }

    private var profileScopeKey: String {
        "\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)"
    }

    private var homeLoadTaskKey: String {
        let dayEpoch = Int(currentDayStart.timeIntervalSince1970)
        return "\(profileScopeKey)|\(dayEpoch)|\(timeZoneID)"
    }

    private var currentSeasonInfo: (season: AnimeSeasonOption, year: Int) {
        AnimeSeasonOption.current(date: currentDayStart)
    }

    private var nextSeasonInfo: (season: AnimeSeasonOption, year: Int) {
        AnimeSeasonOption.next(from: currentSeasonInfo.season, year: currentSeasonInfo.year)
    }

    private var filteredTodaySchedule: [AnimeCard] {
        AnimeCatalogHelpers.filterMature(todaySchedule, mode: effectiveMatureMode)
    }

    private var heroItems: [AnimeCard] {
        guard let feed else { return [] }
        let pool = AnimeCatalogHelpers.filterMature(
            AnimeCatalogHelpers.deduplicated(feed.trending + feed.season),
            mode: effectiveMatureMode
        )
        let withArt = pool.filter {
            usesBillboardHero
                ? ($0.background != nil || $0.posterFallback != nil || $0.poster != nil)
                : ($0.posterFallback != nil || $0.poster != nil)
        }
        return Array((withArt.isEmpty ? pool : withArt).prefix(6))
    }

    private var currentHeroItem: AnimeCard? {
        let list = heroItems
        guard !list.isEmpty else { return nil }
        return list[min(selectedHeroIndex, list.count - 1)]
    }

    private var trimmedCategorySearch: String {
        categorySearchText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var effectiveCategoryGenre: String {
        guard let activeCategory else { return "" }
        switch activeCategory {
        case .genre(let value): return value
        case .tag: return categoryExtraGenre
        }
    }

    private var effectiveCategoryTag: String {
        guard let activeCategory else { return "" }
        switch activeCategory {
        case .genre: return categoryExtraTag
        case .tag(let value): return value
        }
    }

    private var activeCategoryExtraFilters: [(id: String, label: String, clear: () -> Void)] {
        guard let activeCategory else { return [] }
        var list: [(id: String, label: String, clear: () -> Void)] = []
        switch activeCategory {
        case .genre:
            if !categoryExtraTag.isEmpty {
                list.append(("tag", AnimeCatalogHelpers.tagLabel(categoryExtraTag), { categoryExtraTag = "" }))
            }
        case .tag:
            if !categoryExtraGenre.isEmpty {
                list.append(("genre", AnimeCatalogHelpers.genreLabel(categoryExtraGenre), { categoryExtraGenre = "" }))
            }
        }
        if !categoryFormat.isEmpty, let label = AnimeCatalogHelpers.formatLabel(categoryFormat) {
            list.append(("format", label, { categoryFormat = "" }))
        }
        if !categoryStatus.isEmpty, let label = AnimeCatalogHelpers.statusLabel(categoryStatus) {
            list.append(("status", label, { categoryStatus = "" }))
        }
        if !categorySeason.isEmpty, let opt = AnimeSeasonOption(rawValue: categorySeason) {
            list.append(("season", opt.label, { categorySeason = "" }))
        }
        if categoryYear > 0 {
            list.append(("year", String(categoryYear), { categoryYear = 0 }))
        }
        if categorySort != "POPULARITY_DESC",
           let label = AnimeCatalogHelpers.sorts.first(where: { $0.id == categorySort })?.label {
            list.append(("sort", label, { categorySort = "POPULARITY_DESC" }))
        }
        return list
    }

    private var activeCategoryFilterCount: Int {
        activeCategoryExtraFilters.count
    }

    private var hasExtraCategoryFilters: Bool {
        activeCategoryFilterCount > 0
    }

    private var isCategoryNarrowedToGrid: Bool {
        !trimmedCategorySearch.isEmpty || hasExtraCategoryFilters
    }

    private var categoryShowcaseTaskKey: String {
        "\(activeCategory?.queryKey ?? "")|\(profileScopeKey)|\(effectiveMatureMode)"
    }

    private var categoryGridTaskKey: String {
        "\(activeCategory?.queryKey ?? "")|\(trimmedCategorySearch)|\(effectiveCategoryGenre)|\(effectiveCategoryTag)|\(categoryFormat)|\(categoryStatus)|\(categorySeason)|\(categoryYear)|\(categorySort)|\(profileScopeKey)|\(effectiveMatureMode)"
    }

    private var categoryHeroItem: AnimeCard? {
        let pool = AnimeCatalogHelpers.filterMature(categoryPopularItems, mode: effectiveMatureMode)
        let withArt = pool.filter {
            usesBillboardHero
                ? ($0.background != nil || $0.posterFallback != nil || $0.poster != nil)
                : ($0.posterFallback != nil || $0.poster != nil)
        }
        return withArt.first ?? pool.first
    }

    private var activeTintHeroItem: AnimeCard? {
        if activeCategory != nil {
            if isCategoryNarrowedToGrid {
                let pool = AnimeCatalogHelpers.filterMature(categoryGridItems, mode: effectiveMatureMode)
                let withArt = pool.first {
                    usesBillboardHero
                        ? ($0.background != nil || $0.posterFallback != nil || $0.poster != nil)
                        : ($0.posterFallback != nil || $0.poster != nil)
                }
                return withArt ?? pool.first ?? categoryHeroItem
            }
            return categoryHeroItem
        }
        return currentHeroItem
    }

    private var categoryGridColumns: [GridItem] {
        let minWidth: CGFloat = isRegular
            ? max(140, (cardStyle.posterWidth * (164.0 / 110.0)).rounded())
            : max(104, cardStyle.posterWidth - 2)
        let spacing: CGFloat = isRegular ? 16 : 8
        return [GridItem(.adaptive(minimum: minWidth, maximum: minWidth * 1.45), spacing: spacing)]
    }

    private var isHeroAutoplayEligible: Bool {
        model.settings.heroAutoplay
            && !reduceMotion
            && activeCategory == nil
            && heroItems.count > 1
            && model.selectedTab == .anime
            && scenePhase == .active
            && !showingSchedule
            && !showingBrowse
            && selectedBrowse == nil
            && !showingTrackers
            && !showingCategoriesOverlay
            && !showingCategoryFiltersSheet
            && !showingArchiveSheet
            && quickPlayRequest == nil
            && !model.showingSettings
            && !model.showingProfileSwitcher
            && !model.showingWatchParty
            && !model.showingSignIn
    }

    private var heroAutoplayKey: String {
        "\(isHeroAutoplayEligible)|\(heroItems.count)|\(selectedHeroIndex)"
    }

    private func cachedLogo(for id: String) -> String? {
        guard let logo = heroLogos[id], !logo.isEmpty else { return nil }
        return logo
    }

    private func resolvedLogo(for item: AnimeCard) -> String? {
        if let logo = item.logo, !logo.isEmpty {
            return logo
        }
        return cachedLogo(for: item.id)
    }

    private func portraitHeroArtworkURL(for item: AnimeCard) -> String? {
        // Prefer clean textless AniList portrait key art so PolarTitleLogo never double-logos.
        item.posterFallback ?? item.background ?? item.poster
    }

    private func billboardHeroArtworkURL(for item: AnimeCard) -> String? {
        // Prefer 16:9 widescreen fanart for iPad & landscape billboards.
        item.background ?? item.posterFallback ?? item.poster
    }

    private func activeHeroArtworkURL(for item: AnimeCard) -> String? {
        usesBillboardHero ? billboardHeroArtworkURL(for: item) : portraitHeroArtworkURL(for: item)
    }

    private func heroCard(for item: AnimeCard) -> Card {
        let art = activeHeroArtworkURL(for: item)
        return Card(
            id: item.id,
            kind: item.kind,
            name: AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles),
            poster: art,
            background: art,
            logo: resolvedLogo(for: item),
            releaseInfo: item.year.map(String.init),
            rating: AnimeCatalogHelpers.formatScore(item.score, format: animeScoreFormat)
        )
    }

    var body: some View {
        applyTasksAndObservers(
            applySheetsAndCovers(
                applyChromeAndNavigation(animeScrollStage)
            )
        )
    }

    @ViewBuilder
    private var animeScrollStage: some View {
        ScrollViewReader { scrollProxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: isRegular ? 24 : 20) {
                    if isRegular {
                        regularBrowseHeaderRow
                    }

                    animeMainContent
                }
                .padding(.top, isRegular ? 6 : (isPhoneLandscape ? 8 : 10))
                .padding(.bottom, PolarSpacing.xl)
                .id("anime.top")
                .background(alignment: .top) {
                    BrowseHeaderScrollOffsetProbe()
                }
            }
            .contentMargins(.top, browseHeaderHeight, for: .scrollContent)
            .contentMargins(.top, browseHeaderIndicatorInset, for: .scrollIndicators)
            .modifier(
                AnimeScrollChromeModifier(
                    headerExpandedHeight: browseHeaderHeight,
                    disableCollapse: isRegular || isPhoneLandscape,
                    backdropFill: $headerFill,
                    isCollapsed: $isHeaderCollapsed,
                    contentTopInset: $topInset,
                    scrollToTopNonce: scrollToTopNonce,
                    reduceMotion: reduceMotion,
                    onScrollYChange: { scrollY in
                        let maxReach = max(heroHeight + 260, pageHeight * 0.78) + 64
                        let clampedWash = max(-240, min(maxReach, scrollY))
                        if abs(clampedWash - washScrollY) > 0.5 {
                            washScrollY = clampedWash
                        }
                    }
                )
            )
            .scrollDismissesKeyboard(.interactively)
            .scrollContentBackground(.hidden)
            .background(alignment: .top) {
                ArtTintWashView(
                    tint: activeTint,
                    reach: max(heroHeight + 260, pageHeight * 0.78),
                    overscroll: 240
                )
                .offset(y: -240 - washScrollY)
                .ignoresSafeArea(edges: [.top, .horizontal])
            }
            .background(PolarColors.canvas.ignoresSafeArea())
            .onChange(of: scrollToTopNonce) { _, _ in
                if #unavailable(iOS 18.0) {
                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui) {
                        scrollProxy.scrollTo("anime.top", anchor: .top)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var animeMainContent: some View {
        if let activeCategory {
            categoryInlineContent(category: activeCategory)
        } else if let feed {
            animeFeedContent(feed: feed)
        } else if loading {
            hubLoadingSkeleton
        } else if let errorMessage {
            PolarErrorState(
                title: PolarL10n.string("apple_library.animeHubLoadErrorTitle", defaultValue: "Couldn't Load Anime Hub"),
                message: errorMessage,
                icon: "sparkles",
                onRetry: { Task { await loadHome(force: true) } }
            )
            .padding(.top, 40)
        } else {
            PolarEmptyState(
                icon: "sparkles",
                title: PolarL10n.string("apple_library.animeHubUnavailableTitle", defaultValue: "Anime Hub Unavailable"),
                message: PolarL10n.string(
                    "apple_library.animeHubUnavailableMessage",
                    defaultValue: "Pull down or tap Reload to refresh seasonal anime."
                ),
                actionTitle: PolarL10n.string("apple_library.reload", defaultValue: "Reload"),
                actionIcon: "arrow.clockwise",
                action: { Task { await loadHome(force: true) } }
            )
            .padding(.top, 40)
        }
    }

    @ViewBuilder
    private func animeFeedContent(feed: AnimeHomeFeed) -> some View {
        let spotlight = heroItems
        if !spotlight.isEmpty {
            animeHeroCarousel(spotlight)
        }

        if !filteredTodaySchedule.isEmpty {
            airingTodayShelf
        }

        seasonalExplorerSection(feed: feed)

        let featuredIDs = Set(spotlight.map(\.id))
        let trendingAll = AnimeCatalogHelpers.filterMature(
            AnimeCatalogHelpers.deduplicated(feed.trending),
            mode: effectiveMatureMode
        )
        let trendingUnique = trendingAll.filter { !featuredIDs.contains($0.id) }
        let trendingShelfItems = trendingUnique.count >= 6 ? trendingUnique : trendingAll
        let trendingNowTitle = PolarL10n.string("apple_library.animeTrendingNow", defaultValue: "Trending Now")
        animePosterShelf(
            title: trendingNowTitle,
            items: trendingShelfItems,
            destination: BrowseDestination(
                id: "trending",
                title: trendingNowTitle,
                sort: "TRENDING_DESC"
            )
        )

        let upcomingItems = AnimeCatalogHelpers.filterMature(
            AnimeCatalogHelpers.deduplicated(feed.upcoming),
            mode: effectiveMatureMode
        )
        if seasonalMode != .upcoming, !upcomingItems.isEmpty {
            let nextInfo = nextSeasonInfo
            animePosterShelf(
                title: PolarL10n.format(
                    "apple_library.animeComingInSeason",
                    defaultValue: "Coming in %1$@ %2$@",
                    nextInfo.season.label,
                    String(nextInfo.year)
                ),
                items: upcomingItems,
                destination: BrowseDestination(
                    id: "upcoming:\(nextInfo.season.rawValue):\(nextInfo.year)",
                    title: PolarL10n.format(
                        "apple_library.animeSeasonYearTitle",
                        defaultValue: "%1$@ %2$@ Anime",
                        nextInfo.season.label,
                        String(nextInfo.year)
                    ),
                    season: nextInfo.season.rawValue,
                    year: nextInfo.year,
                    sort: "POPULARITY_DESC"
                )
            )
        }

        animePosterShelf(
            title: PolarL10n.string("apple_library.animeSortHighestRated", defaultValue: "Highest Rated"),
            items: AnimeCatalogHelpers.filterMature(
                AnimeCatalogHelpers.deduplicated(feed.top),
                mode: effectiveMatureMode
            ),
            destination: BrowseDestination(
                id: "top",
                title: PolarL10n.string("apple_library.animeHighestRatedTitle", defaultValue: "Highest Rated Anime"),
                sort: "SCORE_DESC"
            )
        )

        animePosterShelf(
            title: PolarL10n.string("apple_library.animeSortMostPopular", defaultValue: "Most Popular"),
            items: AnimeCatalogHelpers.filterMature(
                AnimeCatalogHelpers.deduplicated(feed.popular),
                mode: effectiveMatureMode
            ),
            destination: BrowseDestination(
                id: "popular",
                title: PolarL10n.string("apple_library.animeMostPopularTitle", defaultValue: "Most Popular Anime"),
                sort: "POPULARITY_DESC"
            )
        )

        animePosterShelf(
            title: L10n.Anime.movies,
            items: AnimeCatalogHelpers.filterMature(
                AnimeCatalogHelpers.deduplicated(feed.movies),
                mode: effectiveMatureMode
            ),
            destination: BrowseDestination(
                id: "movies",
                title: L10n.Anime.movies,
                format: "MOVIE",
                sort: "POPULARITY_DESC"
            )
        )
    }

    private func applyChromeAndNavigation<Content: View>(_ content: Content) -> some View {
        content
            .onGeometryChange(for: CGSize.self) { $0.size } action: { size in
                pageWidth = size.width
                pageHeight = size.height
            }
            .overlay(alignment: .top) {
                if !isRegular {
                    PolarCollapsingBrowseHeader(
                        isCollapsed: isHeaderCollapsed,
                        backdropFill: headerFill,
                        tint: activeTint,
                        singleRow: isPhoneLandscape,
                        leading: {
                            animeHeaderLockup
                        },
                        trailing: {
                            HStack(spacing: 2) {
                                headerIconButton(
                                    icon: "calendar.badge.clock",
                                    label: PolarL10n.string("apple_library.animeAiringSchedule", defaultValue: "Airing Schedule")
                                ) {
                                    showingSchedule = true
                                }
                                moreOptionsMenu
                                profileHeaderMenu
                            }
                        },
                        pills: {
                            animeHeaderPills(horizontalPadding: isPhoneLandscape ? 4 : PolarSpacing.sm)
                        }
                    )
                }
            }
            .toolbar(isRegular ? .visible : .hidden, for: .navigationBar)
            .navigationTitle(L10n.Anime.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if isRegular {
                    ToolbarItemGroup(placement: .topBarTrailing) {
                        headerIconButton(
                            icon: "calendar.badge.clock",
                            label: PolarL10n.string("apple_library.animeAiringSchedule", defaultValue: "Airing Schedule")
                        ) {
                            showingSchedule = true
                        }
                        moreOptionsMenu
                        profileHeaderMenu
                    }
                }
            }
            .navigationDestination(isPresented: $showingSchedule) {
                AnimeScheduleView(model: model)
            }
            .navigationDestination(isPresented: $showingBrowse) {
                AnimeBrowseView(model: model)
            }
            .navigationDestination(item: $selectedBrowse) { dest in
                AnimeBrowseView(
                    model: model,
                    initialGenre: dest.genre,
                    initialTag: dest.tag,
                    initialFormat: dest.format,
                    initialStatus: dest.status,
                    initialSeason: dest.season,
                    initialYear: dest.year,
                    initialSort: dest.sort,
                    customTitle: dest.title
                )
            }
            .navigationDestination(isPresented: $showingTrackers) {
                TrackersSettingsView(model: model)
            }
    }

    private func applySheetsAndCovers<Content: View>(_ content: Content) -> some View {
        content
            .fullScreenCover(isPresented: $showingCategoriesOverlay) {
                AnimeCategoriesGlassOverlay(
                    selected: activeCategory,
                    onPick: { picked in
                        selectCategory(picked)
                    },
                    onClose: {
                        showingCategoriesOverlay = false
                    }
                )
                .polarityPreferences(model.settings)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .presentationBackground(.clear)
            }
            .sheet(isPresented: $showingCategoryFiltersSheet) {
                AnimeFiltersSheetView(
                    model: model,
                    sort: $categorySort,
                    genre: $categoryExtraGenre,
                    tag: $categoryExtraTag,
                    format: $categoryFormat,
                    status: $categoryStatus,
                    season: $categorySeason,
                    year: $categoryYear,
                    matureContent: $matureContent,
                    showGenrePicker: activeCategory?.isTag == true,
                    showThemePicker: activeCategory?.isGenre == true,
                    title: activeCategory.map {
                        PolarL10n.format("apple_library.animeCategoryFiltersTitle", defaultValue: "%1$@ Filters", $0.label)
                    } ?? PolarL10n.string("apple_library.filtersTitle", defaultValue: "Filters"),
                    hasActiveFilters: hasExtraCategoryFilters,
                    onReset: {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            resetCategoryRefinements(closeSearch: false)
                        }
                    },
                    onDone: { showingCategoryFiltersSheet = false }
                )
                .polarityPreferences(model.settings)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
            }
            .sheet(isPresented: $showingArchiveSheet) {
                archiveSeasonSheet
                    .polarityPreferences(model.settings)
                    .preferredColorScheme(model.settings.resolvedColorScheme)
                    .tint(PolarColors.ink)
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
            }
    }

    private var artworkLogoTaskIDs: [String] {
        var ids = heroItems.map(\.id)
        if let heroId = categoryHeroItem?.id {
            ids.append(heroId)
        }
        return ids
    }

    private func applyTasksAndObservers<Content: View>(_ content: Content) -> some View {
        content
            .refreshable {
                await handleRefresh()
            }
            .task(id: homeLoadTaskKey) {
                if feed != nil, loadedScopeKey == profileScopeKey, loadedTaskKey == homeLoadTaskKey {
                    return
                }
                await loadHome(force: false)
            }
            .task(id: categoryShowcaseTaskKey) {
                guard let activeCategory else { return }
                await loadCategoryShowcase(for: activeCategory)
            }
            .task(id: categoryGridTaskKey) {
                await handleCategoryGridTask()
            }
            .task(id: "\(activeTintHeroItem?.id ?? "")|\(usesBillboardHero)") {
                await handleActiveTintTask()
            }
            .task(id: artworkLogoTaskIDs) {
                await resolveArtworkLogos()
            }
            .task(id: "\(seasonalMode.rawValue)|\(archiveSeason.rawValue)|\(archiveYear)|\(profileScopeKey)") {
                guard seasonalMode == .archive else { return }
                await loadArchiveSeason()
            }
            .onChange(of: isCategoryNarrowedToGrid) { _, _ in
                isHeaderCollapsed = false
                headerFill = 0
                scrollToTopNonce += 1
            }
            .onChange(of: heroItems.count) { _, newCount in
                if newCount > 0, selectedHeroIndex >= newCount {
                    suppressNextHeroHaptic = true
                    selectedHeroIndex = 0
                }
            }
            .onChange(of: selectedHeroIndex) { _, _ in
                if suppressNextHeroHaptic {
                    suppressNextHeroHaptic = false
                } else {
                    heroSwipeHapticNonce += 1
                }
            }
            .sensoryFeedback(.impact(flexibility: .soft), trigger: heroSwipeHapticNonce)
            .onReceive(NotificationCenter.default.publisher(for: .NSCalendarDayChanged)) { _ in
                syncDayClock()
            }
            .onReceive(NotificationCenter.default.publisher(for: .NSSystemTimeZoneDidChange)) { _ in
                syncDayClock()
            }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active {
                    syncDayClock()
                }
            }
    }

    private func handleRefresh() async {
        syncDayClock()
        if let activeCategory {
            if isCategoryNarrowedToGrid {
                await loadCategoryGridPage(reset: true)
            } else {
                await loadCategoryShowcase(for: activeCategory)
            }
        } else {
            await loadHome(force: true)
            if seasonalMode == .archive {
                await loadArchiveSeason()
            }
        }
    }

    private func handleCategoryGridTask() async {
        guard activeCategory != nil else { return }
        if !isCategoryNarrowedToGrid {
            if !categoryPopularItems.isEmpty {
                categoryGridToken += 1
                categoryGridItems = categoryPopularItems
                categoryGridPage = 1
                categoryGridHasNextPage = categoryPopularHasNextPage
                categoryGridError = nil
                categoryGridPaginationError = nil
                categoryGridLoading = false
                categoryGridLoadingMore = false
            }
            return
        }
        let debounceMs = trimmedCategorySearch.isEmpty ? 60 : 280
        try? await Task.sleep(for: .milliseconds(debounceMs))
        guard !Task.isCancelled else { return }
        await loadCategoryGridPage(reset: true)
    }

    private func handleActiveTintTask() async {
        guard let item = activeTintHeroItem else {
            withAnimation(reduceMotion ? PolarMotion.reduced : .easeInOut(duration: 0.5)) {
                activeTint = nil
            }
            return
        }
        let itemId = item.id
        let artURL = activeHeroArtworkURL(for: item)
        if let extracted = await ArtTintExtractor.shared.tint(for: artURL) {
            guard !Task.isCancelled, activeTintHeroItem?.id == itemId else { return }
            withAnimation(reduceMotion ? PolarMotion.reduced : .easeInOut(duration: 0.9)) {
                activeTint = extracted
            }
        }
    }

    private func syncDayClock() {
        let nextDay = Calendar.current.startOfDay(for: .now)
        let nextTZ = TimeZone.current.identifier
        if nextDay != currentDayStart {
            currentDayStart = nextDay
        }
        if nextTZ != timeZoneID {
            timeZoneID = nextTZ
        }
    }

    // MARK: - Unified Browse Header Actions & Chips

    private func headerIconButton(icon: String, label: String, action: @escaping () -> Void) -> some View {
        Button {
            PolarHaptics.selection()
            action()
        } label: {
            Image(systemName: icon)
                .font(.polar(21, weight: .regular, relativeTo: .title3))
                .foregroundStyle(PolarColors.ink)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(PolarIconPressStyle())
        .accessibilityLabel(label)
    }

    private var moreOptionsMenu: some View {
        let restricted = ViewingLimit.active(for: model).isRestricted
        return Menu {
            Button {
                showingBrowse = true
            } label: {
                Label(
                    PolarL10n.string("apple_library.animeBrowseAndFilter", defaultValue: "Browse & Filter"),
                    systemImage: "line.3.horizontal.decrease.circle"
                )
            }
            Button {
                showingTrackers = true
            } label: {
                Label(
                    PolarL10n.string("apple_library.animeTrackersMenu", defaultValue: "AniList & MyAnimeList"),
                    systemImage: "arrow.triangle.2.circlepath"
                )
            }
            if !restricted {
                Divider()
                Menu {
                    Picker(PolarL10n.string("apple_library.animeMatureLabel", defaultValue: "Mature (18+)"), selection: $matureContent) {
                        ForEach(AnimeCatalogHelpers.matureModes, id: \.id) { mode in
                            Text(mode.label).tag(mode.id)
                        }
                    }
                } label: {
                    Label(
                        PolarL10n.string("apple_library.animeMatureLabel", defaultValue: "Mature (18+)"),
                        systemImage: "eye.slash"
                    )
                }
            }
        } label: {
            Image(systemName: "ellipsis.circle")
                .font(.polar(21, weight: .regular, relativeTo: .title3))
                .foregroundStyle(PolarColors.ink)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(PolarL10n.string("apple_library.animeMoreOptionsA11y", defaultValue: "More Anime Options"))
    }

    private var profileHeaderMenu: some View {
        Button {
            PolarHaptics.selection()
            model.showingProfileSwitcher = true
        } label: {
            profileAvatarTile
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(PolarIconPressStyle())
        .accessibilityLabel(
            model.activeProfile.map {
                PolarL10n.format(
                    "apple_library.profileAndSettingsNamedA11y",
                    defaultValue: "%1$@, Profile and Settings",
                    $0.name
                )
            } ?? PolarL10n.string("apple_library.profileAndSettingsA11y", defaultValue: "Profile and Settings")
        )
    }

    private var profileAvatarTile: some View {
        ProfileAvatarView(
            avatarID: model.activeProfile?.avatar,
            name: model.activeProfile?.name ?? L10n.Account.guestMode,
            size: 28,
            showBorder: false,
            cornerRadius: 6
        )
    }

    /// Left-aligned `"Anime"` lockup morphing to `"Anime | <Category>"` (`19pt SemiBold ink 0.78`) matching Home's `PolarWordmark(sectionTitle:)`.
    private var animeHeaderLockup: some View {
        HStack(alignment: .center, spacing: 10) {
            Text(L10n.Anime.title)
                .polarText(.pageTitle)
                .foregroundStyle(PolarColors.ink)
                .lineLimit(1)

            if let categoryTitle = activeCategory?.label, !categoryTitle.isEmpty {
                Rectangle()
                    .fill(PolarColors.hairlineStrong)
                    .frame(width: 1, height: 19)
                    .accessibilityHidden(true)

                Text(categoryTitle)
                    .font(.polar(19, weight: .semibold, relativeTo: .title3))
                    .foregroundStyle(PolarColors.ink.opacity(0.78))
                    .lineLimit(1)
                    .contentTransition(.interpolate)
            }
        }
        .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick, value: activeCategory)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            activeCategory.map {
                PolarL10n.format("apple_library.animeWithCategoryA11y", defaultValue: "Anime, %1$@", $0.label)
            } ?? L10n.Anime.title
        )
        .accessibilityAddTraits(.isHeader)
    }

    /// iPad `.regular` top header inside scroll content (matching Home's `ViewThatFits` layout with zero sidebar collision).
    private var regularBrowseHeaderRow: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: 16) {
                animeHeaderLockup
                Spacer(minLength: 12)
                animeHeaderPills(horizontalPadding: 0)
            }

            VStack(alignment: .leading, spacing: 10) {
                animeHeaderLockup
                animeHeaderPills(horizontalPadding: 0)
            }
        }
        .padding(.horizontal, horizontalGutter)
    }

    private var animeHeaderPills: some View {
        animeHeaderPills(horizontalPadding: PolarSpacing.sm)
    }

    private func animeHeaderPills(horizontalPadding: CGFloat) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            animeChipStrip
                .fixedSize(horizontal: true, vertical: false)
                .padding(.horizontal, horizontalPadding)
                .padding(.vertical, 4)
        }
        .scrollClipDisabled(!isPhoneLandscape)
        .sensoryFeedback(.selection, trigger: activeCategory)
    }

    private var animeChipStrip: some View {
        PolarGlassChipGroup {
            if let category = activeCategory {
                PolarGlassChip(active: false, square: true, glassID: ("clear", chipGlass), action: {
                    selectCategory(nil)
                }) {
                    Image(systemName: "xmark")
                        .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                }
                .accessibilityLabel(
                    PolarL10n.string("apple_library.animeClearCategoryA11y", defaultValue: "Clear category filter")
                )

                PolarGlassChip(active: true, glassID: ("categories", chipGlass), action: {
                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick) {
                        showingCategoriesOverlay = true
                    }
                }) {
                    Text(category.label)
                        .lineLimit(1)
                        .contentTransition(.interpolate)
                    Image(systemName: "chevron.down")
                        .font(.polar(11, weight: .bold, relativeTo: .caption2))
                }
                .accessibilityLabel(
                    PolarL10n.format("apple_library.animeCategorySelectedA11y", defaultValue: "Category: %1$@", category.label)
                )
                .accessibilityHint(
                    PolarL10n.string("apple_library.animeChooseAnotherCategoryHint", defaultValue: "Choose another category")
                )

                PolarGlassChip(
                    active: showingCategorySearch || !trimmedCategorySearch.isEmpty,
                    square: true,
                    glassID: ("category-search", chipGlass),
                    action: {
                        toggleCategorySearch()
                    }
                ) {
                    Image(systemName: "magnifyingglass")
                        .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                }
                .accessibilityLabel(
                    showingCategorySearch
                        ? PolarL10n.string("apple_library.hideSearchA11y", defaultValue: "Hide search")
                        : PolarL10n.format("apple_library.searchInNamedPrompt", defaultValue: "Search in %1$@", category.label)
                )

                PolarGlassChip(
                    active: hasExtraCategoryFilters,
                    square: activeCategoryFilterCount == 0,
                    glassID: ("category-filters", chipGlass),
                    action: {
                        PolarHaptics.selection()
                        showingCategoryFiltersSheet = true
                    }
                ) {
                    Image(systemName: "line.3.horizontal.decrease")
                        .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                    if activeCategoryFilterCount > 0 {
                        Text(PolarL10n.shared.formatNumber(activeCategoryFilterCount))
                            .font(.system(size: 11, weight: .bold).monospacedDigit())
                            .foregroundStyle(PolarColors.accentForeground(forHex: accentHex))
                            .frame(minWidth: 18, minHeight: 18)
                            .padding(.horizontal, activeCategoryFilterCount > 9 ? 5 : 0)
                            .background(accent, in: Capsule())
                            .accessibilityHidden(true)
                            .transition(.scale.combined(with: .opacity))
                    }
                }
                .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy, value: activeCategoryFilterCount)
                .accessibilityLabel(
                    activeCategoryFilterCount > 0
                        ? PolarL10n.format(
                            "apple_library.filtersActiveA11y",
                            defaultValue: "Filters, %1$lld active",
                            Int64(activeCategoryFilterCount)
                        )
                        : PolarL10n.string("apple_library.filtersTitle", defaultValue: "Filters")
                )
            } else {
                PolarGlassChip(active: false, glassID: ("schedule", chipGlass), action: {
                    PolarHaptics.selection()
                    showingSchedule = true
                }) {
                    Text(L10n.Anime.schedule)
                        .lineLimit(1)
                }
                .accessibilityIdentifier("Weekly Schedule")

                PolarGlassChip(active: false, glassID: ("categories", chipGlass), action: {
                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick) {
                        showingCategoriesOverlay = true
                    }
                }) {
                    Text(PolarL10n.string("apple_library.categories", defaultValue: "Categories"))
                        .lineLimit(1)
                        .contentTransition(.interpolate)
                    Image(systemName: "chevron.down")
                        .font(.polar(11, weight: .bold, relativeTo: .caption2))
                }
                .accessibilityLabel(PolarL10n.string("apple_library.categories", defaultValue: "Categories"))
                .accessibilityHint(
                    PolarL10n.string("apple_library.animeChooseCategoryHint", defaultValue: "Choose an anime category")
                )

                PolarGlassChip(active: false, glassID: ("browse", chipGlass), action: {
                    PolarHaptics.selection()
                    showingBrowse = true
                }) {
                    Text(PolarL10n.string("apple_library.animeBrowseAllChip", defaultValue: "Browse All"))
                        .lineLimit(1)
                }
                .accessibilityIdentifier("Browse & Filter")
            }
        }
    }

    private func selectCategory(_ next: AnimeCategory?) {
        let changed = activeCategory != next
        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
            activeCategory = next
            showingCategoriesOverlay = false
            if changed {
                resetCategoryRefinements(closeSearch: true)
                isHeaderCollapsed = false
                headerFill = 0
                categoryPopularItems = []
                categoryPopularHasNextPage = false
                categoryTopRatedItems = []
                categoryAiringItems = []
                categoryShowcaseError = nil
                categoryGridItems = []
                categoryGridPage = 1
                categoryGridHasNextPage = false
                categoryGridError = nil
                categoryGridPaginationError = nil
                scrollToTopNonce += 1
            }
        }
    }

    private func resetCategoryRefinements(closeSearch: Bool = false) {
        categoryExtraGenre = ""
        categoryExtraTag = ""
        categoryFormat = ""
        categoryStatus = ""
        categorySeason = ""
        categoryYear = 0
        categorySort = "POPULARITY_DESC"
        if closeSearch {
            categorySearchText = ""
            showingCategorySearch = false
            categorySearchFocused = false
        }
    }

    private func toggleCategorySearch() {
        let opening = !showingCategorySearch
        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
            showingCategorySearch = opening
            if opening {
                isHeaderCollapsed = false
                scrollToTopNonce += 1
            } else {
                categorySearchFocused = false
            }
        }
        if opening {
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(80))
                if showingCategorySearch {
                    categorySearchFocused = true
                }
            }
        }
    }

    // MARK: - Inline Category View (Search Bar, Active Filters, Hero, Shelves & Paginated Grid)

    @ViewBuilder
    private func categoryInlineContent(category: AnimeCategory) -> some View {
        if showingCategorySearch {
            inlineCategorySearchBar(category: category)
        }

        if hasExtraCategoryFilters || (!showingCategorySearch && !trimmedCategorySearch.isEmpty) {
            activeCategoryFiltersRow
        }

        if isCategoryNarrowedToGrid {
            categoryFilteredGridContent(category: category)
        } else if categoryShowcaseLoading && categoryPopularItems.isEmpty {
            hubLoadingSkeleton
        } else if let showcaseError = categoryShowcaseError, categoryPopularItems.isEmpty {
            PolarErrorState(
                title: PolarL10n.format(
                    "apple_library.animeCategoryLoadErrorTitle",
                    defaultValue: "Couldn't Load %1$@ Anime",
                    category.label
                ),
                message: showcaseError,
                icon: "sparkles",
                onRetry: { Task { await loadCategoryShowcase(for: category) } }
            )
            .padding(.top, 40)
        } else if categoryPopularItems.isEmpty {
            PolarEmptyState(
                icon: "sparkles",
                title: PolarL10n.format(
                    "apple_library.animeCategoryEmptyTitle",
                    defaultValue: "No %1$@ Anime Found",
                    category.label
                ),
                message: PolarL10n.string(
                    "apple_library.animeCategoryEmptyMessage",
                    defaultValue: "Try another category or browse all anime."
                ),
                actionTitle: PolarL10n.string("apple_library.animeBackToAnime", defaultValue: "Back to Anime"),
                actionIcon: "arrow.uturn.backward",
                action: { selectCategory(nil) }
            )
            .padding(.top, 40)
        } else {
            if let hero = categoryHeroItem {
                categoryHeroStage(hero)
            }

            let popularFiltered = AnimeCatalogHelpers.filterMature(categoryPopularItems, mode: effectiveMatureMode)
            let popularWithoutHero = categoryHeroItem.map { hero in
                popularFiltered.filter { $0.id != hero.id }
            } ?? popularFiltered
            let popularShelfItems = popularWithoutHero.count >= 6 ? popularWithoutHero : popularFiltered
            let popularCategoryTitle = PolarL10n.format(
                "apple_library.animePopularCategory",
                defaultValue: "Popular %1$@ Anime",
                category.label
            )
            animePosterShelf(
                title: popularCategoryTitle,
                items: popularShelfItems,
                destination: BrowseDestination(
                    id: "cat:popular:\(category.queryKey)",
                    title: popularCategoryTitle,
                    genre: category.genreParam,
                    tag: category.tagParam,
                    sort: "POPULARITY_DESC"
                )
            )

            let topFiltered = AnimeCatalogHelpers.filterMature(categoryTopRatedItems, mode: effectiveMatureMode)
            if !topFiltered.isEmpty {
                let topRatedTitle = PolarL10n.format(
                    "apple_library.animeTopRatedCategory",
                    defaultValue: "Top Rated %1$@",
                    category.label
                )
                animePosterShelf(
                    title: topRatedTitle,
                    items: topFiltered,
                    destination: BrowseDestination(
                        id: "cat:top:\(category.queryKey)",
                        title: topRatedTitle,
                        genre: category.genreParam,
                        tag: category.tagParam,
                        sort: "SCORE_DESC"
                    )
                )
            }

            let airingFiltered = AnimeCatalogHelpers.filterMature(categoryAiringItems, mode: effectiveMatureMode)
            if !airingFiltered.isEmpty {
                let airingTitle = PolarL10n.format(
                    "apple_library.animeAiringNewCategory",
                    defaultValue: "Airing & New in %1$@",
                    category.label
                )
                animePosterShelf(
                    title: airingTitle,
                    items: airingFiltered,
                    showAiring: true,
                    destination: BrowseDestination(
                        id: "cat:airing:\(category.queryKey)",
                        title: airingTitle,
                        genre: category.genreParam,
                        tag: category.tagParam,
                        sort: "TRENDING_DESC"
                    )
                )
            }

            if !categoryGridItems.isEmpty {
                VStack(alignment: .leading, spacing: 12) {
                    PolarSectionHeader(
                        PolarL10n.format(
                            "apple_library.animeAllCategory",
                            defaultValue: "All %1$@ Anime",
                            category.label
                        )
                    )
                    .padding(.horizontal, horizontalGutter)

                    categoryPosterGridBody
                }
            }
        }
    }

    private func inlineCategorySearchBar(category: AnimeCategory) -> some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.chip, style: .continuous)
        return HStack(spacing: 10) {
            Image(systemName: "magnifyingglass")
                .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                .foregroundStyle(PolarColors.inkSecondary)
                .accessibilityHidden(true)

            TextField(
                PolarL10n.format("apple_library.animeSearchCategoryPrompt", defaultValue: "Search %1$@ anime", category.label),
                text: $categorySearchText
            )
            .font(.polar(15, weight: .regular, relativeTo: .body))
            .foregroundStyle(PolarColors.ink)
            .focused($categorySearchFocused)
            .submitLabel(.search)
            .autocorrectionDisabled()
            .textInputAutocapitalization(.never)
            .onSubmit {
                categorySearchFocused = false
            }

            if !categorySearchText.isEmpty {
                Button {
                    categorySearchText = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.polar(16, weight: .medium, relativeTo: .subheadline))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .frame(width: 32, height: 32)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(PolarL10n.string("apple_library.clearSearch", defaultValue: "Clear Search"))
            }

            Button(L10n.Common.done) {
                withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                    categorySearchFocused = false
                    if trimmedCategorySearch.isEmpty {
                        showingCategorySearch = false
                    }
                }
            }
            .font(.polar(14, weight: .semibold, relativeTo: .subheadline))
            .foregroundStyle(PolarColors.inkSecondary)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 44)
        .polarGlass(in: shape, interactive: true)
        .padding(.horizontal, horizontalGutter)
        .transition(reduceMotion ? .opacity : .opacity.combined(with: .move(edge: .top)))
    }

    private var activeCategoryFiltersRow: some View {
        let extraFilters = activeCategoryExtraFilters
        let showSearchPill = !showingCategorySearch && !trimmedCategorySearch.isEmpty
        let pillCount = extraFilters.count + (showSearchPill ? 1 : 0)

        return ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                if showSearchPill {
                    activeFilterPill(
                        icon: "magnifyingglass",
                        label: trimmedCategorySearch,
                        accessibilityLabel: PolarL10n.format(
                            "apple_library.clearSearchTermA11y",
                            defaultValue: "Clear search %1$@",
                            trimmedCategorySearch
                        )
                    ) {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            categorySearchText = ""
                        }
                    }
                }

                ForEach(extraFilters, id: \.id) { filter in
                    activeFilterPill(
                        label: filter.label,
                        accessibilityLabel: PolarL10n.format(
                            "apple_library.removeFilterA11y",
                            defaultValue: "Remove %1$@ filter",
                            filter.label
                        )
                    ) {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            filter.clear()
                        }
                    }
                }

                if pillCount >= 2 {
                    Button {
                        PolarHaptics.selection()
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            resetCategoryRefinements(closeSearch: true)
                        }
                    } label: {
                        Text(L10n.Common.reset)
                            .font(.polar(12, weight: .medium, relativeTo: .caption))
                            .foregroundStyle(PolarColors.inkTertiary)
                            .padding(.horizontal, 6)
                            .frame(minHeight: 36)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(PolarIconPressStyle())
                    .accessibilityLabel(PolarL10n.string("apple_library.resetAllFilters", defaultValue: "Reset All Filters"))
                }
            }
            .padding(.horizontal, horizontalGutter)
        }
        .scrollClipDisabled(!isPhoneLandscape)
    }

    private func activeFilterPill(
        icon: String? = nil,
        label: String,
        accessibilityLabel: String,
        action: @escaping () -> Void
    ) -> some View {
        Button {
            PolarHaptics.selection()
            action()
        } label: {
            HStack(spacing: 5) {
                if let icon {
                    Image(systemName: icon)
                        .font(.polar(10, weight: .semibold, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.inkTertiary)
                }
                Text(label)
                    .font(.polar(12, weight: .medium, relativeTo: .caption).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineLimit(1)
                Image(systemName: "xmark")
                    .font(.polar(9, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            .padding(.horizontal, 10)
            .frame(height: 28)
            .background(PolarColors.fill2, in: Capsule())
            .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
            .frame(minHeight: 36)
            .contentShape(Rectangle())
        }
        .buttonStyle(PolarPressStyle())
        .accessibilityLabel(accessibilityLabel)
    }

    private func categoryHeroStage(_ item: AnimeCard) -> some View {
        let heroHorizontalPadding: CGFloat = usesBillboardHero ? horizontalGutter : 24
        let card = heroCard(for: item)
        let resumable = model.continueWatching.contains { $0.metaId == item.id }
        let blurMature = AnimeCatalogHelpers.shouldBlurMature(item, mode: effectiveMatureMode)

        return Group {
            if usesBillboardHero {
                AnimeBillboardHeroCard(
                    item: item,
                    card: card,
                    model: model,
                    isRegular: isRegular,
                    animeScoreFormat: animeScoreFormat,
                    showCountdown: animeCardCountdown,
                    isResumable: resumable,
                    isQuickPlaying: quickPlayingId == item.id,
                    blurMature: blurMature,
                    onQuickPlay: {
                        Task { await quickPlay(item, card: card) }
                    }
                )
            } else {
                AnimePortraitHeroCard(
                    item: item,
                    card: card,
                    model: model,
                    animeScoreFormat: animeScoreFormat,
                    showCountdown: animeCardCountdown,
                    isResumable: resumable,
                    isQuickPlaying: quickPlayingId == item.id,
                    blurMature: blurMature,
                    onQuickPlay: {
                        Task { await quickPlay(item, card: card) }
                    }
                )
            }
        }
        .id("\(item.id)|\(usesBillboardHero)")
        .frame(height: heroHeight)
        .padding(.horizontal, heroHorizontalPadding)
    }

    @ViewBuilder
    private func categoryFilteredGridContent(category: AnimeCategory) -> some View {
        let heading = trimmedCategorySearch.isEmpty
            ? PolarL10n.format("apple_library.animeCategoryHeading", defaultValue: "%1$@ Anime", category.label)
            : PolarL10n.format("apple_library.animeResultsInCategory", defaultValue: "Results in %1$@", category.label)

        VStack(alignment: .leading, spacing: 12) {
            PolarSectionHeader(heading, count: categoryGridLoading ? nil : categoryGridItems.count)
                .padding(.horizontal, horizontalGutter)

            if categoryGridItems.isEmpty && categoryGridLoading {
                LazyVGrid(columns: categoryGridColumns, spacing: isRegular ? 18 : 14) {
                    ForEach(0..<12, id: \.self) { _ in
                        PolarSkeleton(cornerRadius: PolarRadii.poster)
                            .aspectRatio(2.0 / 3.0, contentMode: .fit)
                    }
                }
                .padding(.horizontal, horizontalGutter)
            } else if let gridError = categoryGridError, categoryGridItems.isEmpty {
                PolarErrorState(
                    title: PolarL10n.format(
                        "apple_library.animeCategoryLoadErrorTitle",
                        defaultValue: "Couldn't Load %1$@ Anime",
                        category.label
                    ),
                    message: gridError,
                    icon: "wifi.exclamationmark",
                    onRetry: { Task { await loadCategoryGridPage(reset: true) } }
                )
                .padding(.top, 32)
            } else if categoryGridItems.isEmpty {
                let restricted = ViewingLimit.active(for: model).isRestricted
                PolarEmptyState(
                    icon: "sparkles",
                    title: PolarL10n.string("apple_library.animeNoMatchesTitle", defaultValue: "No Anime Matched"),
                    message: restricted
                        ? PolarL10n.format(
                            "apple_library.animeNoMatchesRestricted",
                            defaultValue: "%1$@. Try clearing a filter or searching another title.",
                            ViewingLimit.notice
                        )
                        : PolarL10n.format(
                            "apple_library.animeCategoryNoMatchesMessage",
                            defaultValue: "Try clearing a filter or searching another title in %1$@.",
                            category.label
                        ),
                    actionTitle: PolarL10n.string("apple_library.resetFilters", defaultValue: "Reset Filters"),
                    actionIcon: "arrow.counterclockwise",
                    action: {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            resetCategoryRefinements(closeSearch: true)
                        }
                    }
                )
                .padding(.top, 32)
            } else {
                categoryPosterGridBody
            }
        }
    }

    @ViewBuilder
    private var categoryPosterGridBody: some View {
        ZStack(alignment: .top) {
            LazyVGrid(columns: categoryGridColumns, spacing: isRegular ? 18 : 14) {
                ForEach(Array(categoryGridItems.enumerated()), id: \.element.id) { index, item in
                    categoryGridPosterCell(item)
                        .onAppear {
                            let threshold = max(0, categoryGridItems.count - 4)
                            if index >= threshold,
                               categoryGridHasNextPage,
                               !categoryGridLoading,
                               !categoryGridLoadingMore,
                               categoryGridPaginationError == nil {
                                Task { await loadCategoryGridPage(reset: false) }
                            }
                        }
                }

                if categoryGridLoadingMore {
                    ForEach(0..<3, id: \.self) { _ in
                        PolarSkeleton(cornerRadius: PolarRadii.poster)
                            .aspectRatio(2.0 / 3.0, contentMode: .fit)
                    }
                }
            }
            .padding(.horizontal, horizontalGutter)
            .opacity(categoryGridLoading ? 0.52 : 1.0)
            .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: categoryGridLoading)

            if categoryGridLoading {
                PolarSpinner(controlSize: .small)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .polarGlass(in: Capsule())
                    .padding(.top, PolarSpacing.sm)
                    .transition(.opacity)
            }
        }

        if let paginationError = categoryGridPaginationError {
            VStack(spacing: 8) {
                Text(CoreDiagnostics.redact(paginationError))
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.inkSecondary)
                    .multilineTextAlignment(.center)
                Button(PolarL10n.string("apple_library.retryLoadingMore", defaultValue: "Retry Loading More")) {
                    categoryGridPaginationError = nil
                    Task { await loadCategoryGridPage(reset: false) }
                }
                .buttonStyle(PolarGlassButtonStyle())
            }
            .frame(maxWidth: .infinity)
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, PolarSpacing.sm)
        }
    }

    private func categoryGridPosterCell(_ item: AnimeCard) -> some View {
        let displayCard = AnimeCatalogHelpers.card(for: item, titlePreference: animeTitles, scoreFormat: animeScoreFormat)
        let titleText = AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles)
        let caption = secondaryPosterCaption(for: item, showAiring: false)
        let blurMature = AnimeCatalogHelpers.shouldBlurMature(item, mode: effectiveMatureMode)
        let hasInlineRating = cardStyle.ratingsShown && !cardStyle.ratingOnPoster && !(displayCard.rating ?? "").isEmpty

        return TitleDrawerButton(
            card: displayCard,
            anime: item,
            imageURL: item.poster ?? item.posterFallback ?? item.background,
            cornerRadius: PolarRadii.poster,
            accessibilityLabel: AnimeCatalogHelpers.cardAccessibilityLabel(
                for: item,
                includeAiring: item.airingEpisode != nil,
                titlePreference: animeTitles,
                scoreFormat: animeScoreFormat,
                showCountdown: animeCardCountdown,
                showRatings: cardStyle.ratingsShown,
                isSaved: model.isSaved(item.id)
            )
        ) {
            VStack(alignment: .leading, spacing: 6) {
                PosterCard(
                    card: displayCard,
                    isSaved: model.isSaved(item.id),
                    showCaption: false,
                    fallbackPosterURL: item.posterFallback,
                    logoURL: item.logo,
                    overlayTitleOnTextlessArt: true
                )
                .overlay {
                    if blurMature {
                        AnimeMatureCoverOverlay()
                            .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                    }
                }
                .aspectRatio(2.0 / 3.0, contentMode: .fit)

                if cardStyle.showTitles || cardStyle.showDetails || hasInlineRating {
                    VStack(alignment: .leading, spacing: 2) {
                        if cardStyle.showTitles {
                            Text(titleText)
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                        }
                        if cardStyle.showDetails || hasInlineRating {
                            HStack(spacing: 6) {
                                if hasInlineRating, let rating = displayCard.rating {
                                    PolarInlineRating(rating: rating)
                                        .fixedSize(horizontal: true, vertical: false)
                                }
                                if cardStyle.showDetails {
                                    if let caption {
                                        Text(caption)
                                            .font(.polar(11, weight: .regular, relativeTo: .caption2).monospacedDigit())
                                            .foregroundStyle(PolarColors.inkSecondary)
                                            .lineLimit(1)
                                    } else if !hasInlineRating {
                                        Text(" ")
                                            .font(.polar(11, weight: .regular, relativeTo: .caption2))
                                            .lineLimit(1)
                                            .opacity(0)
                                            .accessibilityHidden(true)
                                    }
                                }
                            }
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                }
            }
        }
        .contextMenu {
            AnimeCardContextMenu(
                item: item,
                displayCard: displayCard,
                model: model,
                onQuickPlay: {
                    Task { await quickPlay(item, card: displayCard) }
                }
            )
        }
        .accessibilityHint(PolarL10n.string("apple_library.opensAnimeDetailsHint", defaultValue: "Opens anime details"))
    }

    // MARK: - Sheets (Season Archive)

    private var archiveSeasonSheet: some View {
        NavigationStack {
            Form {
                Section {
                    Picker(PolarL10n.string("apple_library.animeSeasonLabel", defaultValue: "Season"), selection: $archiveSeason) {
                        ForEach(AnimeSeasonOption.allCases) { opt in
                            Text(opt.label).tag(opt)
                        }
                    }
                    Picker(PolarL10n.string("apple_library.animeYearLabel", defaultValue: "Year"), selection: $archiveYear) {
                        ForEach(AnimeCatalogHelpers.archiveYears, id: \.self) { y in
                            Text(String(y)).tag(y)
                        }
                    }
                } header: {
                    PolarGroupedSectionHeader(
                        PolarL10n.string("apple_library.animeBrowseSeasonArchive", defaultValue: "Browse Season Archive")
                    )
                }
                .polarGroupedRow()
            }
            .polarGroupedList()
            .navigationTitle(PolarL10n.string("apple_library.animeSeasonArchive", defaultValue: "Season Archive"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.Common.cancel) { showingArchiveSheet = false }
                        .foregroundStyle(PolarColors.ink)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(PolarL10n.string("apple_library.showAction", defaultValue: "Show")) {
                        seasonalMode = .archive
                        showingArchiveSheet = false
                    }
                    .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
    }

    // MARK: - Hero Carousel (Phone Portrait r16 & iPad/Landscape Widescreen Billboard r12)

    private func animeHeroCarousel(_ items: [AnimeCard]) -> some View {
        let heroHorizontalPadding: CGFloat = usesBillboardHero ? horizontalGutter : 24

        return TabView(selection: $selectedHeroIndex) {
            ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                let card = heroCard(for: item)
                let resumable = model.continueWatching.contains { $0.metaId == item.id }
                let blurMature = AnimeCatalogHelpers.shouldBlurMature(item, mode: effectiveMatureMode)

                Group {
                    if usesBillboardHero {
                        AnimeBillboardHeroCard(
                            item: item,
                            card: card,
                            model: model,
                            isRegular: isRegular,
                            animeScoreFormat: animeScoreFormat,
                            showCountdown: animeCardCountdown,
                            isResumable: resumable,
                            isQuickPlaying: quickPlayingId == item.id,
                            blurMature: blurMature,
                            onQuickPlay: {
                                Task { await quickPlay(item, card: card) }
                            }
                        )
                    } else {
                        AnimePortraitHeroCard(
                            item: item,
                            card: card,
                            model: model,
                            animeScoreFormat: animeScoreFormat,
                            showCountdown: animeCardCountdown,
                            isResumable: resumable,
                            isQuickPlaying: quickPlayingId == item.id,
                            blurMature: blurMature,
                            onQuickPlay: {
                                Task { await quickPlay(item, card: card) }
                            }
                        )
                    }
                }
                .padding(.horizontal, heroHorizontalPadding)
                .tag(index)
            }
        }
        .tabViewStyle(.page(indexDisplayMode: .never))
        .frame(height: heroHeight)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(
            currentHeroItem.map {
                let name = AnimeCatalogHelpers.displayTitle(for: $0, preference: animeTitles)
                return PolarL10n.format(
                    "apple_library.animeFeaturedPositionA11y",
                    defaultValue: "Featured Anime, %1$lld of %2$lld, %3$@",
                    Int64(selectedHeroIndex + 1),
                    Int64(items.count),
                    name
                )
            } ?? PolarL10n.string("apple_library.animeFeaturedA11y", defaultValue: "Featured Anime")
        )
        .accessibilityAdjustableAction { direction in
            guard items.count > 1 else { return }
            switch direction {
            case .increment:
                withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui) {
                    selectedHeroIndex = (selectedHeroIndex + 1) % items.count
                }
            case .decrement:
                withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui) {
                    selectedHeroIndex = (selectedHeroIndex - 1 + items.count) % items.count
                }
            @unknown default:
                break
            }
        }
        .task(id: heroAutoplayKey) {
            guard isHeroAutoplayEligible else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(8))
                guard !Task.isCancelled, isHeroAutoplayEligible else { return }
                // Check drawer presentation outside `body` so opening/closing a title drawer
                // never invalidates `AnimeHubView.body`, while autoplay stays paused.
                if drawer?.isPresented == true {
                    continue
                }
                suppressNextHeroHaptic = true
                withAnimation(.easeInOut(duration: 0.45)) {
                    selectedHeroIndex = (selectedHeroIndex + 1) % items.count
                }
            }
        }
    }

    // MARK: - Airing Today Landscape Shelf (alwaysShowSubtitle: true)

    private var airingTodayShelf: some View {
        VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(L10n.Anime.airingToday, onSeeAll: {
                showingSchedule = true
            })
            .padding(.horizontal, horizontalGutter)

            TimelineView(.periodic(from: .now, by: 60)) { context in
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: shelfGap) {
                        ForEach(filteredTodaySchedule.prefix(16), id: \.id) { item in
                            airingTodayCard(item: item, now: context.date)
                        }
                    }
                    .padding(.horizontal, horizontalGutter)
                }
            }
        }
    }

    private func airingTodayCard(item: AnimeCard, now: Date) -> some View {
        let displayCard = AnimeCatalogHelpers.card(for: item, titlePreference: animeTitles, scoreFormat: animeScoreFormat)
        let titleText = AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles)
        let localTime = item.airingAt.map(AnimeCatalogHelpers.localClockTime)
            ?? PolarL10n.string("apple_library.today", defaultValue: "Today")
        let left = item.airingAt.map { AnimeCatalogHelpers.secondsUntil($0, now: now) }
        let isAired = (left ?? 1) <= 0
        let epText = item.airingEpisode.map {
            PolarL10n.format("apple_library.episodeShort", defaultValue: "Ep %1$lld", Int64($0))
        }
        let countdownLabel: String? = item.airingAt.flatMap { airingAt in
            if isAired { return PolarL10n.string("apple_library.aired", defaultValue: "Aired") }
            return animeCardCountdown
                ? PolarL10n.format(
                    "apple_library.inCountdown",
                    defaultValue: "in %1$@",
                    AnimeCatalogHelpers.countdownString(until: airingAt, now: now)
                )
                : nil
        }
        let subtitle = [epText, localTime, countdownLabel].compactMap { $0 }.joined(separator: " · ")
        let backdropArt = item.background ?? item.posterFallback ?? item.poster
        let blurMature = AnimeCatalogHelpers.shouldBlurMature(item, mode: effectiveMatureMode)

        return TitleDrawerButton(
            card: displayCard,
            anime: item,
            imageURL: backdropArt,
            cornerRadius: PolarRadii.card,
            accessibilityLabel: AnimeCatalogHelpers.cardAccessibilityLabel(
                for: item,
                includeAiring: true,
                now: now,
                titlePreference: animeTitles,
                scoreFormat: animeScoreFormat,
                showCountdown: animeCardCountdown,
                showRatings: cardStyle.ratingsShown,
                isSaved: model.isSaved(item.id)
            )
        ) {
            LandscapeCard(
                title: titleText,
                subtitle: subtitle,
                imageURL: backdropArt,
                logoURL: resolvedLogo(for: item),
                rating: AnimeCatalogHelpers.formatScore(item.score, format: animeScoreFormat),
                alwaysShowSubtitle: true
            )
            .overlay {
                if blurMature {
                    AnimeMatureCoverOverlay()
                        .clipShape(RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
                }
            }
            .frame(width: airingCardWidth)
        }
        .contextMenu {
            AnimeCardContextMenu(
                item: item,
                displayCard: displayCard,
                model: model,
                onQuickPlay: {
                    Task { await quickPlay(item, card: displayCard) }
                }
            )
        }
        .accessibilityHint(PolarL10n.string("apple_library.opensAnimeDetailsHint", defaultValue: "Opens anime details"))
    }

    private func inlineListEmptyNote(_ text: String) -> some View {
        Text(text)
            .polarText(.caption)
            .foregroundStyle(PolarColors.inkSecondary)
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, 6)
    }

    // MARK: - Seasonal Anime Explorer (44pt+ Inline Season Menu)

    private func seasonalExplorerSection(feed: AnimeHomeFeed) -> some View {
        let current = currentSeasonInfo
        let next = nextSeasonInfo
        let activeSeason: (season: AnimeSeasonOption, year: Int) = switch seasonalMode {
        case .current: current
        case .upcoming: next
        case .archive: (archiveSeason, archiveYear)
        }

        let headerTitle = PolarL10n.format(
            "apple_library.animeSeasonYear",
            defaultValue: "%1$@ %2$@",
            activeSeason.season.label,
            String(activeSeason.year)
        )

        let rawCards: [AnimeCard] = switch seasonalMode {
        case .current: AnimeCatalogHelpers.deduplicated(feed.season)
        case .upcoming: AnimeCatalogHelpers.deduplicated(feed.upcoming)
        case .archive: archiveItems
        }
        let displayedCards = AnimeCatalogHelpers.filterMature(rawCards, mode: effectiveMatureMode)

        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: PolarSpacing.xs) {
                Menu {
                    let thisSeasonLabel = PolarL10n.format(
                        "apple_library.animeThisSeasonWithYear",
                        defaultValue: "This Season (%1$@ %2$@)",
                        current.season.label,
                        String(current.year)
                    )
                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            seasonalMode = .current
                        }
                    } label: {
                        if seasonalMode == .current {
                            Label(thisSeasonLabel, systemImage: "checkmark")
                        } else {
                            Text(thisSeasonLabel)
                        }
                    }

                    let nextSeasonLabel = PolarL10n.format(
                        "apple_library.animeNextSeasonWithYear",
                        defaultValue: "Next Season (%1$@ %2$@)",
                        next.season.label,
                        String(next.year)
                    )
                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            seasonalMode = .upcoming
                        }
                    } label: {
                        if seasonalMode == .upcoming {
                            Label(nextSeasonLabel, systemImage: "checkmark")
                        } else {
                            Text(nextSeasonLabel)
                        }
                    }

                    Divider()

                    Button {
                        showingArchiveSheet = true
                    } label: {
                        Label(
                            PolarL10n.string("apple_library.animeBrowseArchiveEllipsis", defaultValue: "Browse Archive…"),
                            systemImage: "calendar"
                        )
                    }
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(headerTitle)
                            .polarText(.section)
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        Image(systemName: "chevron.down")
                            .font(.polar(13, weight: .bold, relativeTo: .subheadline))
                            .foregroundStyle(PolarColors.ink.opacity(0.50))
                    }
                    .frame(minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .accessibilityLabel(
                    PolarL10n.format("apple_library.animeSeasonSelectorA11y", defaultValue: "Season selector, %1$@", headerTitle)
                )
                .accessibilityAddTraits(.isHeader)

                Spacer(minLength: PolarSpacing.xs)

                Button {
                    PolarHaptics.selection()
                    selectedBrowse = BrowseDestination(
                        id: "season:\(activeSeason.season.rawValue):\(activeSeason.year)",
                        title: PolarL10n.format(
                            "apple_library.animeSeasonYearTitle",
                            defaultValue: "%1$@ %2$@ Anime",
                            activeSeason.season.label,
                            String(activeSeason.year)
                        ),
                        season: activeSeason.season.rawValue,
                        year: activeSeason.year,
                        sort: "POPULARITY_DESC"
                    )
                } label: {
                    Image(systemName: "chevron.forward")
                        .font(.polar(15, weight: .bold, relativeTo: .subheadline))
                        .foregroundStyle(PolarColors.ink.opacity(0.55))
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PolarIconPressStyle())
                .accessibilityLabel(
                    PolarL10n.format(
                        "apple_library.animeBrowseAllSeasonA11y",
                        defaultValue: "Browse all %1$@ anime",
                        headerTitle
                    )
                )
            }
            .padding(.horizontal, horizontalGutter)
            .sensoryFeedback(.selection, trigger: seasonalMode)

            if seasonalMode == .archive && archiveLoading && displayedCards.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: shelfGap) {
                        ForEach(0..<5, id: \.self) { _ in
                            PolarSkeleton(cornerRadius: PolarRadii.poster)
                                .frame(width: shelfPosterWidth, height: (shelfPosterWidth * 1.5).rounded())
                        }
                    }
                    .padding(.horizontal, horizontalGutter)
                }
            } else if seasonalMode == .archive, let archiveError, displayedCards.isEmpty {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(
                            PolarL10n.format(
                                "apple_library.animeSeasonLoadError",
                                defaultValue: "Couldn't load %1$@ %2$@",
                                archiveSeason.label,
                                String(archiveYear)
                            )
                        )
                        .polarText(.headline)
                        .foregroundStyle(PolarColors.ink)
                        Text(CoreDiagnostics.redact(archiveError))
                            .polarText(.caption)
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(2)
                    }
                    Spacer()
                    Button(PolarL10n.string("apple_library.tryAgain", defaultValue: "Try Again")) {
                        Task { await loadArchiveSeason() }
                    }
                    .buttonStyle(PolarGlassButtonStyle())
                }
                .padding(12)
                .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
                .padding(.horizontal, horizontalGutter)
            } else if displayedCards.isEmpty {
                inlineListEmptyNote(
                    PolarL10n.format(
                        "apple_library.animeSeasonEmptyNote",
                        defaultValue: "No anime listed for %1$@ %2$@.",
                        activeSeason.season.label,
                        String(activeSeason.year)
                    )
                )
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: shelfGap) {
                        ForEach(displayedCards, id: \.id) { item in
                            animePosterCard(item, showAiring: seasonalMode == .current)
                        }
                    }
                    .padding(.horizontal, horizontalGutter)
                }
            }
        }
    }

    // MARK: - Shelves (PolarSectionHeader + Under-Poster Rating Fix)

    @ViewBuilder
    private func animePosterShelf(
        title: String,
        items: [AnimeCard],
        showAiring: Bool = false,
        destination: BrowseDestination
    ) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                PolarSectionHeader(title, onSeeAll: {
                    selectedBrowse = destination
                })
                .padding(.horizontal, horizontalGutter)

                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: shelfGap) {
                        ForEach(items, id: \.id) { item in
                            animePosterCard(item, showAiring: showAiring)
                        }
                    }
                    .padding(.horizontal, horizontalGutter)
                }
            }
        }
    }

    private func animePosterCard(_ item: AnimeCard, showAiring: Bool) -> some View {
        let posterW = shelfPosterWidth
        let posterH = (posterW * 1.5).rounded()
        let displayCard = AnimeCatalogHelpers.card(for: item, titlePreference: animeTitles, scoreFormat: animeScoreFormat)
        let titleText = AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles)
        let caption = secondaryPosterCaption(for: item, showAiring: showAiring)
        let blurMature = AnimeCatalogHelpers.shouldBlurMature(item, mode: effectiveMatureMode)
        let hasInlineRating = cardStyle.ratingsShown && !cardStyle.ratingOnPoster && !(displayCard.rating ?? "").isEmpty

        return TitleDrawerButton(
            card: displayCard,
            anime: item,
            imageURL: item.poster ?? item.posterFallback ?? item.background,
            cornerRadius: PolarRadii.poster,
            accessibilityLabel: AnimeCatalogHelpers.cardAccessibilityLabel(
                for: item,
                includeAiring: showAiring,
                titlePreference: animeTitles,
                scoreFormat: animeScoreFormat,
                showCountdown: animeCardCountdown,
                showRatings: cardStyle.ratingsShown,
                isSaved: model.isSaved(item.id)
            )
        ) {
            VStack(alignment: .leading, spacing: 6) {
                PosterCard(
                    card: displayCard,
                    isSaved: model.isSaved(item.id),
                    showCaption: false,
                    fallbackPosterURL: item.posterFallback,
                    logoURL: resolvedLogo(for: item),
                    overlayTitleOnTextlessArt: true
                )
                .overlay {
                    if blurMature {
                        AnimeMatureCoverOverlay()
                            .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                    }
                }
                .frame(width: posterW, height: posterH)

                if cardStyle.showTitles || cardStyle.showDetails || hasInlineRating {
                    VStack(alignment: .leading, spacing: 2) {
                        if cardStyle.showTitles {
                            Text(titleText)
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                        }
                        if cardStyle.showDetails || hasInlineRating {
                            HStack(spacing: 6) {
                                if hasInlineRating, let rating = displayCard.rating {
                                    PolarInlineRating(rating: rating)
                                        .fixedSize(horizontal: true, vertical: false)
                                }
                                if cardStyle.showDetails {
                                    if let caption {
                                        Text(caption)
                                            .font(.polar(11, weight: .regular, relativeTo: .caption2).monospacedDigit())
                                            .foregroundStyle(PolarColors.inkSecondary)
                                            .lineLimit(1)
                                    } else if !hasInlineRating {
                                        Text(" ")
                                            .font(.polar(11, weight: .regular, relativeTo: .caption2))
                                            .lineLimit(1)
                                            .opacity(0)
                                            .accessibilityHidden(true)
                                    }
                                }
                            }
                        }
                    }
                    .frame(width: posterW, alignment: .topLeading)
                }
            }
            .frame(width: posterW, alignment: .topLeading)
        }
        .contextMenu {
            AnimeCardContextMenu(
                item: item,
                displayCard: displayCard,
                model: model,
                onQuickPlay: {
                    Task { await quickPlay(item, card: displayCard) }
                }
            )
        }
        .accessibilityHint(PolarL10n.string("apple_library.opensAnimeDetailsHint", defaultValue: "Opens anime details"))
    }

    private func secondaryPosterCaption(for item: AnimeCard, showAiring: Bool) -> String? {
        if showAiring, let ep = item.airingEpisode {
            if animeCardCountdown, let airingAt = item.airingAt, AnimeCatalogHelpers.secondsUntil(airingAt) > 0 {
                return PolarL10n.format(
                    "apple_library.animeEpCountdownCaption",
                    defaultValue: "Ep %1$lld · in %2$@",
                    Int64(ep),
                    AnimeCatalogHelpers.countdownString(until: airingAt)
                )
            }
            return PolarL10n.format("apple_library.episodeShort", defaultValue: "Ep %1$lld", Int64(ep))
        }
        if let label = AnimeCatalogHelpers.localizedSeasonLabel(item.seasonLabel) {
            return label
        }
        var parts: [String] = []
        if let year = item.year { parts.append(String(year)) }
        if let fmt = AnimeCatalogHelpers.formatLabel(item.format) { parts.append(fmt) }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    // MARK: - Loading Skeleton

    private var hubLoadingSkeleton: some View {
        VStack(alignment: .leading, spacing: isRegular ? 24 : 20) {
            PolarSkeleton(cornerRadius: usesBillboardHero ? PolarRadii.billboard : PolarRadii.heroCard)
                .frame(height: heroHeight)
                .padding(.horizontal, usesBillboardHero ? horizontalGutter : 24)

            ForEach(0..<3, id: \.self) { _ in
                VStack(alignment: .leading, spacing: 10) {
                    PolarSkeleton(cornerRadius: 6)
                        .frame(width: 170, height: 22)
                        .padding(.horizontal, horizontalGutter)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: shelfGap) {
                            ForEach(0..<6, id: \.self) { _ in
                                PolarSkeleton(cornerRadius: PolarRadii.poster)
                                    .frame(width: shelfPosterWidth, height: (shelfPosterWidth * 1.5).rounded())
                            }
                        }
                        .padding(.horizontal, horizontalGutter)
                    }
                }
            }
        }
    }

    // MARK: - Networking, Quick Play & Logo Resolution

    private func quickPlay(_ item: AnimeCard, card: Card) async {
        guard quickPlayingId == nil else { return }
        quickPlayingId = item.id
        defer { quickPlayingId = nil }
        if let req = await AnimeCatalogHelpers.quickPlayRequest(
            for: item,
            card: card,
            model: model,
            toast: polarToast
        ) {
            quickPlayRequest = req
        }
    }

    /// Lazily resolves real title logos from `client.meta(kind:id:)` only for Hero spotlight
    /// and inline category Hero cards that did not already arrive with an `AnimeCard.logo`.
    /// Capped at 3 concurrent lookups and batched into a single `@State` update to avoid UI storms.
    private func resolveArtworkLogos() async {
        guard let client = model.client else { return }
        let categoryHeroPool = categoryHeroItem.map { [$0] } ?? []
        let candidates = AnimeCatalogHelpers.deduplicated(heroItems + categoryHeroPool)
            .filter { ($0.logo ?? "").isEmpty && !$0.id.isEmpty && heroLogos[$0.id] == nil }
        guard !candidates.isEmpty else { return }

        let maxConcurrency = 3
        var resolved: [String: String] = [:]
        resolved.reserveCapacity(candidates.count)

        await withTaskGroup(of: (String, String?).self) { group in
            var nextIndex = 0
            let initialBatch = min(maxConcurrency, candidates.count)
            while nextIndex < initialBatch {
                let item = candidates[nextIndex]
                nextIndex += 1
                group.addTask {
                    let logo = (try? await client.meta(kind: item.kind, id: item.id))?.card.logo
                    return (item.id, logo)
                }
            }

            for await (id, logo) in group {
                if Task.isCancelled {
                    group.cancelAll()
                    return
                }
                resolved[id] = logo ?? ""
                if nextIndex < candidates.count {
                    let item = candidates[nextIndex]
                    nextIndex += 1
                    group.addTask {
                        let logo = (try? await client.meta(kind: item.kind, id: item.id))?.card.logo
                        return (item.id, logo)
                    }
                }
            }
        }

        guard !Task.isCancelled, !resolved.isEmpty else { return }
        var updated = heroLogos
        for (id, logo) in resolved {
            updated[id] = logo
        }
        heroLogos = updated
    }

    private nonisolated static func fetchAnimeBrowse(
        client: PolarClient,
        search: String = "",
        genre: String,
        tag: String,
        season: String = "",
        year: UInt16 = 0,
        format: String = "",
        status: String = "",
        sort: String,
        page: UInt32
    ) async throws -> AnimeBrowseResult {
        let browseFilter = AnimeBrowseFilter(
            search: search,
            genre: genre,
            season: season,
            year: year,
            format: format,
            status: status,
            sort: sort,
            page: page
        )
        return tag.isEmpty
            ? try await client.animeBrowse(filter: browseFilter)
            : try await client.animeBrowseTagged(filter: browseFilter, tag: tag)
    }

    private func loadCategoryShowcase(for category: AnimeCategory) async {
        guard let client = model.client else {
            categoryShowcaseLoading = false
            categoryShowcaseError = PolarL10n.string("apple_library.coreUnavailable", defaultValue: "Polarity core is unavailable.")
            return
        }

        categoryShowcaseToken += 1
        let token = categoryShowcaseToken
        categoryShowcaseLoading = true
        categoryShowcaseError = nil

        let viewing = ViewingLimit.active(for: model)
        let matureMode = effectiveMatureMode
        let genre = category.genreParam
        let tag = category.tagParam

        async let popularTask: AnimeBrowseResult = Self.fetchAnimeBrowse(
            client: client,
            genre: genre,
            tag: tag,
            sort: "POPULARITY_DESC",
            page: 1
        )
        async let topRatedTask: [AnimeCard] = {
            (try? await Self.fetchAnimeBrowse(
                client: client,
                genre: genre,
                tag: tag,
                sort: "SCORE_DESC",
                page: 1
            ).items) ?? []
        }()
        async let airingTask: [AnimeCard] = {
            let releasing = (try? await Self.fetchAnimeBrowse(
                client: client,
                genre: genre,
                tag: tag,
                status: "RELEASING",
                sort: "POPULARITY_DESC",
                page: 1
            ).items) ?? []
            if !releasing.isEmpty { return releasing }
            return (try? await Self.fetchAnimeBrowse(
                client: client,
                genre: genre,
                tag: tag,
                sort: "TRENDING_DESC",
                page: 1
            ).items) ?? []
        }()

        do {
            let popularRes = try await popularTask
            let topRaw = await topRatedTask
            let airingRaw = await airingTask
            guard token == categoryShowcaseToken, !Task.isCancelled else { return }

            let popularAllowed = await ViewingLimitCertificationResolver.shared.filterAnime(
                popularRes.items,
                limit: viewing,
                client: client
            )
            let topAllowed = await ViewingLimitCertificationResolver.shared.filterAnime(
                topRaw,
                limit: viewing,
                client: client
            )
            let airingAllowed = await ViewingLimitCertificationResolver.shared.filterAnime(
                airingRaw,
                limit: viewing,
                client: client
            )
            guard token == categoryShowcaseToken, !Task.isCancelled else { return }

            let popularFinal = AnimeCatalogHelpers.deduplicated(
                AnimeCatalogHelpers.filterMature(popularAllowed, mode: matureMode)
            )
            let topFinal = AnimeCatalogHelpers.deduplicated(
                AnimeCatalogHelpers.filterMature(topAllowed, mode: matureMode)
            )
            let airingFinal = AnimeCatalogHelpers.deduplicated(
                AnimeCatalogHelpers.filterMature(airingAllowed, mode: matureMode)
            )

            categoryPopularItems = popularFinal
            categoryPopularHasNextPage = popularRes.hasNextPage
            categoryTopRatedItems = topFinal
            categoryAiringItems = airingFinal
            categoryShowcaseError = nil

            if !isCategoryNarrowedToGrid {
                categoryGridToken += 1
                categoryGridItems = popularFinal
                categoryGridPage = 1
                categoryGridHasNextPage = popularRes.hasNextPage
                categoryGridError = nil
                categoryGridPaginationError = nil
                categoryGridLoading = false
                categoryGridLoadingMore = false
            }
        } catch is CancellationError {
            return
        } catch {
            guard token == categoryShowcaseToken, !Task.isCancelled else { return }
            if categoryPopularItems.isEmpty {
                categoryShowcaseError = error.localizedDescription
            }
        }

        if token == categoryShowcaseToken {
            categoryShowcaseLoading = false
        }
    }

    private func loadCategoryGridPage(reset: Bool) async {
        guard let client = model.client, activeCategory != nil else {
            categoryGridLoading = false
            categoryGridLoadingMore = false
            return
        }

        let token: Int
        if reset {
            categoryGridToken += 1
            token = categoryGridToken
            categoryGridLoading = true
            categoryGridLoadingMore = false
            categoryGridError = nil
            categoryGridPaginationError = nil
        } else {
            guard !categoryGridLoading, !categoryGridLoadingMore, categoryGridHasNextPage else { return }
            token = categoryGridToken
            categoryGridLoadingMore = true
            categoryGridPaginationError = nil
        }

        let search = trimmedCategorySearch
        let genre = effectiveCategoryGenre
        let tag = effectiveCategoryTag
        let clampedYear: UInt16 = categoryYear > 0 && categoryYear <= Int(UInt16.max) ? UInt16(categoryYear) : 0
        let viewing = ViewingLimit.active(for: model)
        let matureMode = effectiveMatureMode

        var currentPage: UInt32 = reset ? 1 : categoryGridPage + 1
        var collected: [AnimeCard] = []
        var moreAvailable = false
        let maxBackfillPages = 3
        var pagesFetched = 0

        do {
            while pagesFetched < maxBackfillPages {
                let result = try await Self.fetchAnimeBrowse(
                    client: client,
                    search: search,
                    genre: genre,
                    tag: tag,
                    season: categorySeason,
                    year: clampedYear,
                    format: categoryFormat,
                    status: categoryStatus,
                    sort: categorySort,
                    page: currentPage
                )
                guard token == categoryGridToken, !Task.isCancelled else { return }

                let viewingAllowed = await ViewingLimitCertificationResolver.shared.filterAnime(
                    result.items,
                    limit: viewing,
                    client: client
                )
                guard token == categoryGridToken, !Task.isCancelled else { return }

                let filtered = AnimeCatalogHelpers.filterMature(viewingAllowed, mode: matureMode)
                collected.append(contentsOf: filtered)
                moreAvailable = result.hasNextPage
                pagesFetched += 1

                if !collected.isEmpty || !moreAvailable {
                    break
                }
                currentPage += 1
            }

            if reset {
                categoryGridItems = AnimeCatalogHelpers.deduplicated(collected)
            } else {
                var seen = Set(categoryGridItems.map(\.id))
                categoryGridItems.append(contentsOf: collected.filter { seen.insert($0.id).inserted })
            }
            categoryGridPage = currentPage
            categoryGridHasNextPage = moreAvailable
            categoryGridError = nil
            categoryGridPaginationError = nil
        } catch is CancellationError {
            return
        } catch {
            guard token == categoryGridToken, !Task.isCancelled else { return }
            if reset {
                categoryGridItems = []
                categoryGridHasNextPage = false
                categoryGridError = error.localizedDescription
            } else {
                categoryGridPaginationError = error.localizedDescription
            }
        }

        if token == categoryGridToken {
            categoryGridLoading = false
            categoryGridLoadingMore = false
        }
    }

    private func loadHome(force: Bool) async {
        guard let client = model.client else {
            loading = false
            errorMessage = PolarL10n.string("apple_library.coreUnavailable", defaultValue: "Polarity core is unavailable.")
            return
        }
        let scope = profileScopeKey
        let taskKey = homeLoadTaskKey
        homeLoadToken += 1
        let token = homeLoadToken

        if loadedScopeKey != scope {
            feed = nil
            todaySchedule = []
            archiveItems = []
            loadedScopeKey = scope
            loadedTaskKey = ""
        }

        let viewing = ViewingLimit.active(for: model)
        if force || feed == nil { loading = true }
        errorMessage = nil

        // Decouple today's airing schedule from `animeHome` so slow schedule calls
        // never block clearing `hubLoadingSkeleton`.
        todayScheduleTask?.cancel()
        todayScheduleTask = Task {
            let fetchedToday = await AnimeCatalogHelpers.fetchLocalTodaySchedule(client: client, now: .now)
            guard !Task.isCancelled else { return }
            let allowedToday = await ViewingLimitCertificationResolver.shared.filterAnime(
                fetchedToday,
                limit: viewing,
                client: client
            )
            guard !Task.isCancelled, token == homeLoadToken, loadedScopeKey == scope else { return }
            todaySchedule = AnimeCatalogHelpers.deduplicated(allowedToday)
        }

        do {
            let fetchedFeed = try await client.animeHome(includeEvergreen: true)
            if Task.isCancelled {
                if token == homeLoadToken {
                    todayScheduleTask?.cancel()
                    loading = false
                }
                return
            }
            guard token == homeLoadToken else { return }

            let resolvedFeed: AnimeHomeFeed
            if viewing.isRestricted {
                let season = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.season, limit: viewing, client: client)
                let trending = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.trending, limit: viewing, client: client)
                let upcoming = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.upcoming, limit: viewing, client: client)
                let top = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.top, limit: viewing, client: client)
                let popular = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.popular, limit: viewing, client: client)
                let movies = await ViewingLimitCertificationResolver.shared.filterAnime(fetchedFeed.movies, limit: viewing, client: client)
                if Task.isCancelled {
                    if token == homeLoadToken {
                        todayScheduleTask?.cancel()
                        loading = false
                    }
                    return
                }
                guard token == homeLoadToken else { return }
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

            feed = resolvedFeed
            loadedTaskKey = taskKey
            if selectedHeroIndex != 0 {
                suppressNextHeroHaptic = true
                selectedHeroIndex = 0
            }
            loading = false
        } catch is CancellationError {
            if token == homeLoadToken {
                todayScheduleTask?.cancel()
                loading = false
            }
            return
        } catch {
            if Task.isCancelled {
                if token == homeLoadToken {
                    todayScheduleTask?.cancel()
                    loading = false
                }
                return
            }
            guard token == homeLoadToken else { return }
            if feed == nil {
                errorMessage = error.localizedDescription
            }
            loading = false
        }
    }

    private func loadArchiveSeason() async {
        guard let client = model.client else { return }
        archiveRequestToken += 1
        let token = archiveRequestToken
        archiveLoading = true
        archiveError = nil

        let clampedYear: UInt16 = archiveYear > 0 && archiveYear <= Int(UInt16.max) ? UInt16(archiveYear) : 0
        do {
            let result = try await client.animeBrowse(
                filter: AnimeBrowseFilter(
                    search: "",
                    genre: "",
                    season: archiveSeason.rawValue,
                    year: clampedYear,
                    format: "",
                    status: "",
                    sort: "POPULARITY_DESC",
                    page: 1
                )
            )
            guard token == archiveRequestToken, !Task.isCancelled else { return }
            let viewing = ViewingLimit.active(for: model)
            let allowed = await ViewingLimitCertificationResolver.shared.filterAnime(result.items, limit: viewing, client: client)
            guard token == archiveRequestToken, !Task.isCancelled else { return }
            archiveItems = AnimeCatalogHelpers.deduplicated(allowed)
            archiveError = nil
        } catch is CancellationError {
            return
        } catch {
            guard token == archiveRequestToken, !Task.isCancelled else { return }
            archiveItems = []
            archiveError = error.localizedDescription
        }
        if token == archiveRequestToken {
            archiveLoading = false
        }
    }
}

// MARK: - Full-Screen Anime Categories Glass Overlay (Matches Home CategoriesGlassOverlay 1:1)

private struct AnimeCategoriesGlassOverlay: View {
    let selected: AnimeCategory?
    let onPick: (AnimeCategory?) -> Void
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
                                Text(PolarL10n.string("apple_library.animeCategoriesTitle", defaultValue: "Anime Categories"))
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
                                .accessibilityLabel(
                                    PolarL10n.string("apple_library.animeCloseCategoriesA11y", defaultValue: "Close Categories")
                                )
                            }
                            .padding(.horizontal, 20)

                            LazyVGrid(
                                columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)],
                                spacing: 4
                            ) {
                                categoryButton(
                                    PolarL10n.string("apple_library.animeAllCategories", defaultValue: "All Categories"),
                                    isSelected: selected == nil
                                ) {
                                    pickCount += 1
                                    onPick(nil)
                                }

                                ForEach(AnimeCatalogHelpers.genres, id: \.self) { genre in
                                    categoryButton(AnimeCatalogHelpers.genreLabel(genre), isSelected: selected == .genre(genre)) {
                                        pickCount += 1
                                        onPick(.genre(genre))
                                    }
                                }
                            }
                            .padding(.horizontal, 20)

                            Text(PolarL10n.string("apple_library.animeThemesHeader", defaultValue: "Themes"))
                                .polarText(.micro)
                                .foregroundStyle(PolarColors.inkTertiary)
                                .padding(.top, 8)

                            LazyVGrid(
                                columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)],
                                spacing: 4
                            ) {
                                ForEach(AnimeCatalogHelpers.tags, id: \.self) { tag in
                                    categoryButton(AnimeCatalogHelpers.tagLabel(tag), isSelected: selected == .tag(tag)) {
                                        pickCount += 1
                                        onPick(.tag(tag))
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
                            Text(PolarL10n.string("apple_library.animeCategoriesTitle", defaultValue: "Anime Categories"))
                                .polarText(.micro)
                                .foregroundStyle(PolarColors.inkTertiary)
                                .padding(.bottom, 10)

                            categoryButton(
                                PolarL10n.string("apple_library.animeAllCategories", defaultValue: "All Categories"),
                                isSelected: selected == nil
                            ) {
                                pickCount += 1
                                onPick(nil)
                            }

                            ForEach(AnimeCatalogHelpers.genres, id: \.self) { genre in
                                categoryButton(AnimeCatalogHelpers.genreLabel(genre), isSelected: selected == .genre(genre)) {
                                    pickCount += 1
                                    onPick(.genre(genre))
                                }
                            }

                            Text(PolarL10n.string("apple_library.animeThemesHeader", defaultValue: "Themes"))
                                .polarText(.micro)
                                .foregroundStyle(PolarColors.inkTertiary)
                                .padding(.top, 18)
                                .padding(.bottom, 6)

                            ForEach(AnimeCatalogHelpers.tags, id: \.self) { tag in
                                categoryButton(AnimeCatalogHelpers.tagLabel(tag), isSelected: selected == .tag(tag)) {
                                    pickCount += 1
                                    onPick(.tag(tag))
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, minHeight: max(0, proxy.size.height - 110), alignment: .top)
                        .padding(.top, 56)
                        .padding(.bottom, 24)
                        .contentShape(Rectangle())
                        .onTapGesture(perform: onClose)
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
            .safeAreaInset(edge: .bottom, spacing: 0) {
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
                        .padding(.top, 20)
                        .padding(.bottom, 16)
                        .accessibilityLabel(
                            PolarL10n.string("apple_library.animeCloseCategoriesA11y", defaultValue: "Close Categories")
                        )
                    }
                    .frame(maxWidth: .infinity)
                    .background(
                        LinearGradient(
                            stops: [
                                .init(color: PolarColors.sheet.opacity(0), location: 0),
                                .init(color: PolarColors.sheet.opacity(0.78), location: 0.35),
                                .init(color: PolarColors.sheet.opacity(0.96), location: 1),
                            ],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                        .ignoresSafeArea(edges: [.bottom, .horizontal])
                    )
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

// MARK: - Conditional Compact Scroll Chrome

private struct AnimeScrollChromeModifier: ViewModifier {
    let headerExpandedHeight: CGFloat
    let disableCollapse: Bool
    @Binding var backdropFill: Double
    @Binding var isCollapsed: Bool
    @Binding var contentTopInset: CGFloat
    let scrollToTopNonce: Int
    let reduceMotion: Bool
    var onScrollYChange: ((CGFloat) -> Void)? = nil

    func body(content: Content) -> some View {
        let tracked = content
            .modifier(
                BrowseHeaderScrollTracker(
                    backdropFill: $backdropFill,
                    isCollapsed: $isCollapsed,
                    contentTopInset: $contentTopInset,
                    headerExpandedHeight: headerExpandedHeight,
                    disableCollapse: disableCollapse,
                    onScrollYChange: onScrollYChange
                )
            )

        if #available(iOS 26.0, *) {
            tracked
                .scrollEdgeEffectStyle(.soft, for: .top)
                .modifier(AnimeScrollToTopModifier(nonce: scrollToTopNonce, reduceMotion: reduceMotion))
        } else if #available(iOS 18.0, *) {
            tracked
                .modifier(AnimeScrollToTopModifier(nonce: scrollToTopNonce, reduceMotion: reduceMotion))
        } else {
            tracked
        }
    }
}

@available(iOS 18.0, *)
private struct AnimeScrollToTopModifier: ViewModifier {
    let nonce: Int
    let reduceMotion: Bool
    @State private var scrollPosition = ScrollPosition(idType: Never.self)

    func body(content: Content) -> some View {
        content
            .scrollPosition($scrollPosition)
            .onChange(of: nonce) { _, _ in
                withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui) {
                    scrollPosition.scrollTo(edge: .top)
                }
            }
    }
}

// MARK: - Anime Hero Metadata Line

private struct AnimeHeroMetaLine: View {
    let item: AnimeCard
    let showRatings: Bool
    let scoreFormat: String
    let showCountdown: Bool
    let now: Date
    var centered: Bool = true

    private var factTokens: [String] {
        var tokens: [String] = []
        if let label = AnimeCatalogHelpers.localizedSeasonLabel(item.seasonLabel) {
            tokens.append(label)
        }
        if let fmt = AnimeCatalogHelpers.formatLabel(item.format) {
            tokens.append(fmt)
        }
        for genre in item.genres.prefix(2) where !genre.isEmpty {
            tokens.append(AnimeCatalogHelpers.genreLabel(genre))
        }
        if let year = item.year {
            let yearString = String(year)
            if !tokens.contains(where: { $0.contains(yearString) }) {
                tokens.append(yearString)
            }
        }
        if showCountdown, let airingAt = item.airingAt, AnimeCatalogHelpers.secondsUntil(airingAt, now: now) > 0 {
            let cd = AnimeCatalogHelpers.countdownString(until: airingAt, now: now)
            if let ep = item.airingEpisode {
                tokens.append(
                    PolarL10n.format("apple_library.animeEpInCountdown", defaultValue: "Ep %1$lld in %2$@", Int64(ep), cd)
                )
            } else {
                tokens.append(PolarL10n.format("apple_library.inCountdown", defaultValue: "in %1$@", cd))
            }
        }
        if tokens.isEmpty {
            tokens.append(
                item.kind == "movie"
                    ? PolarL10n.string("apple_library.animeMovieSingular", defaultValue: "Anime Movie")
                    : L10n.Anime.title
            )
        }
        return Array(tokens.prefix(4))
    }

    var body: some View {
        let tokens = factTokens
        let score = showRatings ? AnimeCatalogHelpers.formatScore(item.score, format: scoreFormat) : nil

        HStack(spacing: 6) {
            ForEach(Array(tokens.enumerated()), id: \.offset) { index, token in
                if index > 0 {
                    Text("•")
                        .font(.polar(9, weight: .bold, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.onArtworkTertiary)
                }
                Text(token)
                    .fontWeight(index == 0 ? .bold : .regular)
                    .monospacedDigit()
            }

            if let score, !score.isEmpty {
                Text("•")
                    .font(.polar(9, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.onArtworkTertiary)
                HStack(spacing: 3) {
                    Image(systemName: "star.fill")
                        .font(.polar(10, weight: .bold, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.imdbGold)
                    Text(score)
                        .fontWeight(.semibold)
                        .monospacedDigit()
                }
            }
        }
        .font(.polar(14, weight: .regular, relativeTo: .subheadline))
        .foregroundStyle(PolarColors.onArtworkInk.opacity(0.92))
        .lineLimit(1)
        .minimumScaleFactor(0.85)
        .frame(maxWidth: .infinity, alignment: centered ? .center : .leading)
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
    }
}

// MARK: - Phone Portrait Anime Hero Card (r16, Lighter Shade, PolarLogoSpot.heroCentered)

private struct AnimePortraitHeroCard: View {
    let item: AnimeCard
    let card: Card
    @Bindable var model: AppModel
    let animeScoreFormat: String
    let showCountdown: Bool
    let isResumable: Bool
    let isQuickPlaying: Bool
    let blurMature: Bool
    let onQuickPlay: () -> Void

    @Environment(\.titleDrawer) private var drawer
    @State private var box = ScreenFrameBox()
    @State private var heroRatings: TitleRatings?
    @State private var heroRatingsCardId: String?

    private var effectiveLogoURL: String? {
        if let logo = card.logo, !logo.isEmpty { return logo }
        if let logo = item.logo, !logo.isEmpty { return logo }
        return nil
    }

    var body: some View {
        let saved = model.isSaved(card.id)
        let artURL = card.background ?? card.poster
        let playTitle = isResumable ? L10n.Detail.resume : L10n.Detail.play
        let shape = RoundedRectangle(cornerRadius: PolarRadii.heroCard, style: .continuous)

        GeometryReader { geo in
            ZStack(alignment: .bottom) {
                PolarImage(url: artURL, maxPixelSize: 1200)
                    .frame(width: geo.size.width, height: geo.size.height)
                    .clipped()

                if blurMature {
                    AnimeMatureCoverOverlay()
                }

                // Spec #20 Sec 5 lighter bottom shade (clear -> 42%, .28@64%, .80@100%)
                LinearGradient(
                    stops: [
                        .init(color: .clear, location: 0.42),
                        .init(color: Color.black.opacity(0.28), location: 0.64),
                        .init(color: Color.black.opacity(0.80), location: 1.00),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )

                VStack(spacing: 14) {
                    PolarTitleLogo(
                        logoURL: effectiveLogoURL,
                        backdropURL: artURL,
                        title: card.name,
                        spot: .heroCentered,
                        maxHeight: 104,
                        alignment: .center,
                        fallbackFont: .polar(34, weight: .heavy, relativeTo: .largeTitle)
                    )
                    .frame(maxWidth: geo.size.width * 0.84, alignment: .center)

                    if showCountdown && item.airingAt != nil {
                        TimelineView(.periodic(from: .now, by: 60)) { context in
                            AnimeHeroMetaLine(
                                item: item,
                                showRatings: model.settings.ratingsEnabled && model.settings.ratingsImdb,
                                scoreFormat: animeScoreFormat,
                                showCountdown: showCountdown,
                                now: context.date,
                                centered: true
                            )
                        }
                    } else {
                        AnimeHeroMetaLine(
                            item: item,
                            showRatings: model.settings.ratingsEnabled && model.settings.ratingsImdb,
                            scoreFormat: animeScoreFormat,
                            showCountdown: showCountdown,
                            now: .now,
                            centered: true
                        )
                    }

                    if model.settings.ratingsEnabled,
                       model.settings.ratingsOnHero,
                       heroRatingsCardId == card.id,
                       let heroRatings {
                        RatingPillsRow(ratings: heroRatings, settings: model.settings, onArtwork: true)
                            .frame(maxWidth: .infinity)
                    }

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
                                    .font(.polar(15, weight: .bold, relativeTo: .headline))
                            }
                            Text(playTitle)
                                .lineLimit(1)
                                .minimumScaleFactor(0.85)
                        }
                        .disabled(isQuickPlaying)
                        .accessibilityLabel(
                            isResumable
                                ? PolarL10n.format("apple_library.resumeTarget", defaultValue: "Resume %1$@", card.name)
                                : PolarL10n.format("apple_library.playTarget", defaultValue: "Play %1$@", card.name)
                        )

                        PolarHeroGlassButton(prominent: false, height: 40) {
                            PolarHaptics.impact(.light)
                            model.toggleLibrary(card: card)
                        } label: {
                            Image(systemName: saved ? "checkmark" : "plus")
                                .font(.polar(16, weight: .semibold, relativeTo: .headline))
                                .contentTransition(.symbolEffect(.replace))
                            Text(PolarL10n.string("apple_library.myList", defaultValue: "My List"))
                                .lineLimit(1)
                                .minimumScaleFactor(0.85)
                        }
                        .accessibilityLabel(
                            saved
                                ? PolarL10n.format(
                                    "apple_library.removeNamedFromMyListA11y",
                                    defaultValue: "Remove %1$@ from My List",
                                    card.name
                                )
                                : PolarL10n.format(
                                    "apple_library.addNamedToMyListA11y",
                                    defaultValue: "Add %1$@ to My List",
                                    card.name
                                )
                        )
                    }
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 16)
            }
            .environment(\.colorScheme, .dark)
        }
        .clipShape(shape)
        .overlay(
            shape.strokeBorder(Color.white.opacity(0.22), lineWidth: 1)
        )
        .shadow(color: Color.black.opacity(0.40), radius: 15, y: 10)
        .trackScreenFrame(box)
        .task(id: "\(card.id)|\(model.settings.ratingsOnHero && model.settings.ratingsEnabled)") {
            let targetId = card.id
            if heroRatingsCardId != targetId {
                heroRatings = nil
                heroRatingsCardId = nil
            }
            guard model.settings.ratingsOnHero,
                  model.settings.ratingsEnabled,
                  heroRatingsCardId != targetId,
                  targetId.hasPrefix("tt"),
                  let client = model.client else { return }
            let fetched = await client.ratings(imdbId: targetId, kind: card.kind)
            guard !Task.isCancelled, card.id == targetId else { return }
            heroRatings = fetched
            heroRatingsCardId = targetId
        }
        .contentShape(shape)
        .onTapGesture {
            openDrawer(artURL: artURL)
        }
        .contextMenu {
            AnimeCardContextMenu(
                item: item,
                displayCard: card,
                model: model,
                onQuickPlay: onQuickPlay
            )
        }
        .accessibilityElement(children: .contain)
        .accessibilityAction(
            named: PolarL10n.string("apple_library.openDetailsAction", defaultValue: "Open Details")
        ) {
            openDrawer(artURL: artURL)
        }
        .opacity(box.hidden ? 0 : 1)
    }

    private func openDrawer(artURL: String?) {
        let frame = box.frame
        let origin = frame.width > 1
            ? TitleDrawerOrigin(frame: frame, imageURL: artURL, cornerRadius: PolarRadii.heroCard, box: box)
            : nil
        drawer?.open(card: card, anime: item, origin: origin)
    }
}

// MARK: - iPad & Landscape Widescreen Anime Billboard Hero (2.353 Aspect, r12, Left-Aligned Body)

private struct AnimeBillboardHeroCard: View {
    let item: AnimeCard
    let card: Card
    @Bindable var model: AppModel
    let isRegular: Bool
    let animeScoreFormat: String
    let showCountdown: Bool
    let isResumable: Bool
    let isQuickPlaying: Bool
    let blurMature: Bool
    let onQuickPlay: () -> Void

    @Environment(\.titleDrawer) private var drawer
    @State private var box = ScreenFrameBox()
    @State private var heroRatings: TitleRatings?
    @State private var heroRatingsCardId: String?

    private var effectiveLogoURL: String? {
        if let logo = item.logo, !logo.isEmpty { return logo }
        if let logo = card.logo, !logo.isEmpty { return logo }
        return nil
    }

    var body: some View {
        let saved = model.isSaved(card.id)
        let artURL = card.background ?? card.poster
        let playTitle = isResumable ? L10n.Detail.resume : L10n.Detail.play
        let synopsis = AnimeCatalogHelpers.cleanDescription(item.description)
        let shape = RoundedRectangle(cornerRadius: PolarRadii.billboard, style: .continuous)

        GeometryReader { geo in
            let leadingInset: CGFloat = isRegular ? 24 : 16
            let bodyMaxWidth = max(240, geo.size.width * 0.56)
            let ctaGap: CGFloat = 10
            let ctaWidth: CGFloat = isRegular
                ? min(236, max(148, (geo.size.width - leadingInset * 2 - ctaGap) / 2))
                : min(190, max(124, (geo.size.width - leadingInset * 2 - ctaGap) / 2))
            let showSynopsis = isRegular || geo.size.height >= 260

            ZStack(alignment: .bottomLeading) {
                PolarImage(url: artURL, maxPixelSize: 1800)
                    .frame(width: geo.size.width, height: geo.size.height)
                    .clipped()

                if blurMature {
                    AnimeMatureCoverOverlay()
                }

                // Spec #20 Sec 5 billboard left shade (.62 -> .36@30% -> clear@58%)
                LinearGradient(
                    stops: [
                        .init(color: Color.black.opacity(0.62), location: 0.00),
                        .init(color: Color.black.opacity(0.36), location: 0.30),
                        .init(color: .clear, location: 0.58),
                    ],
                    startPoint: .leading,
                    endPoint: .trailing
                )

                // Spec #20 Sec 5 billboard bottom shade (clear@45% -> .56)
                LinearGradient(
                    stops: [
                        .init(color: .clear, location: 0.45),
                        .init(color: Color.black.opacity(0.56), location: 1.00),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )

                VStack(alignment: .leading, spacing: isRegular ? 12 : 6) {
                    PolarTitleLogo(
                        logoURL: effectiveLogoURL,
                        backdropURL: artURL,
                        title: card.name,
                        spot: .hero,
                        maxHeight: isRegular ? 130 : 54,
                        alignment: .leading,
                        fallbackFont: .polar(isRegular ? 48 : 26, weight: .heavy, relativeTo: .largeTitle)
                    )
                    .frame(maxWidth: min(452, bodyMaxWidth), alignment: .leading)

                    if showCountdown && item.airingAt != nil {
                        TimelineView(.periodic(from: .now, by: 60)) { context in
                            AnimeHeroMetaLine(
                                item: item,
                                showRatings: model.settings.ratingsEnabled && model.settings.ratingsImdb,
                                scoreFormat: animeScoreFormat,
                                showCountdown: showCountdown,
                                now: context.date,
                                centered: false
                            )
                        }
                        .frame(maxWidth: bodyMaxWidth, alignment: .leading)
                    } else {
                        AnimeHeroMetaLine(
                            item: item,
                            showRatings: model.settings.ratingsEnabled && model.settings.ratingsImdb,
                            scoreFormat: animeScoreFormat,
                            showCountdown: showCountdown,
                            now: .now,
                            centered: false
                        )
                        .frame(maxWidth: bodyMaxWidth, alignment: .leading)
                    }

                    if model.settings.ratingsEnabled,
                       model.settings.ratingsOnHero,
                       heroRatingsCardId == card.id,
                       let heroRatings {
                        RatingPillsRow(ratings: heroRatings, settings: model.settings, onArtwork: true)
                            .frame(maxWidth: bodyMaxWidth, alignment: .leading)
                    }

                    if showSynopsis, let synopsis, !synopsis.isEmpty {
                        Text(synopsis)
                            .polarText(.body)
                            .foregroundStyle(PolarColors.onArtworkInk.opacity(0.86))
                            .lineLimit(3)
                            .multilineTextAlignment(.leading)
                            .frame(maxWidth: bodyMaxWidth, alignment: .leading)
                            .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                    }

                    HStack(spacing: ctaGap) {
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
                                    .font(.polar(15, weight: .bold, relativeTo: .headline))
                            }
                            Text(playTitle)
                                .lineLimit(1)
                                .minimumScaleFactor(0.85)
                        }
                        .frame(width: ctaWidth)
                        .disabled(isQuickPlaying)
                        .accessibilityLabel(
                            isResumable
                                ? PolarL10n.format("apple_library.resumeTarget", defaultValue: "Resume %1$@", card.name)
                                : PolarL10n.format("apple_library.playTarget", defaultValue: "Play %1$@", card.name)
                        )

                        PolarHeroGlassButton(prominent: false, height: 40) {
                            PolarHaptics.impact(.light)
                            model.toggleLibrary(card: card)
                        } label: {
                            Image(systemName: saved ? "checkmark" : "plus")
                                .font(.polar(16, weight: .semibold, relativeTo: .headline))
                                .contentTransition(.symbolEffect(.replace))
                            Text(PolarL10n.string("apple_library.myList", defaultValue: "My List"))
                                .lineLimit(1)
                                .minimumScaleFactor(0.85)
                        }
                        .frame(width: ctaWidth)
                        .accessibilityLabel(
                            saved
                                ? PolarL10n.format(
                                    "apple_library.removeNamedFromMyListA11y",
                                    defaultValue: "Remove %1$@ from My List",
                                    card.name
                                )
                                : PolarL10n.format(
                                    "apple_library.addNamedToMyListA11y",
                                    defaultValue: "Add %1$@ to My List",
                                    card.name
                                )
                        )
                    }
                    .padding(.top, 2)
                }
                .frame(maxWidth: max(bodyMaxWidth, ctaWidth * 2 + ctaGap), alignment: .leading)
                .padding(.leading, leadingInset)
                .padding(.bottom, isRegular ? 22 : 16)
            }
            .environment(\.colorScheme, .dark)
        }
        .clipShape(shape)
        .overlay(
            shape.strokeBorder(PolarColors.onArtworkHairline, lineWidth: 1)
        )
        .shadow(color: Color.black.opacity(0.38), radius: 18, y: 10)
        .trackScreenFrame(box)
        .task(id: "\(card.id)|\(model.settings.ratingsOnHero && model.settings.ratingsEnabled)") {
            let targetId = card.id
            if heroRatingsCardId != targetId {
                heroRatings = nil
                heroRatingsCardId = nil
            }
            guard model.settings.ratingsOnHero,
                  model.settings.ratingsEnabled,
                  heroRatingsCardId != targetId,
                  targetId.hasPrefix("tt"),
                  let client = model.client else { return }
            let fetched = await client.ratings(imdbId: targetId, kind: card.kind)
            guard !Task.isCancelled, card.id == targetId else { return }
            heroRatings = fetched
            heroRatingsCardId = targetId
        }
        .contentShape(shape)
        .onTapGesture {
            openDrawer(artURL: artURL)
        }
        .contextMenu {
            AnimeCardContextMenu(
                item: item,
                displayCard: card,
                model: model,
                onQuickPlay: onQuickPlay
            )
        }
        .accessibilityElement(children: .contain)
        .accessibilityAction(
            named: PolarL10n.string("apple_library.openDetailsAction", defaultValue: "Open Details")
        ) {
            openDrawer(artURL: artURL)
        }
        .opacity(box.hidden ? 0 : 1)
    }

    private func openDrawer(artURL: String?) {
        let frame = box.frame
        let origin = frame.width > 1
            ? TitleDrawerOrigin(frame: frame, imageURL: artURL, cornerRadius: PolarRadii.billboard, box: box)
            : nil
        drawer?.open(card: card, anime: item, origin: origin)
    }
}
