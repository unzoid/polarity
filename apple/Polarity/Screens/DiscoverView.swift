import PolarKit
import SwiftUI

enum DiscoverEra: String, CaseIterable, Identifiable {
    case any = ""
    case y2020s = "2020s"
    case y2010s = "2010s"
    case y2000s = "2000s"
    case classic = "classic"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .any: PolarL10n.string("apple_browse.anyEra", defaultValue: "Any Era")
        case .y2020s: PolarL10n.string("apple_browse.era2020s", defaultValue: "2020s")
        case .y2010s: PolarL10n.string("apple_browse.era2010s", defaultValue: "2010s")
        case .y2000s: PolarL10n.string("apple_browse.era2000s", defaultValue: "2000s")
        case .classic: PolarL10n.string("apple_browse.eraPre2000", defaultValue: "Pre-2000")
        }
    }

    func matches(card: Card) -> Bool {
        guard self != .any else { return true }
        guard let year = Self.releaseYear(from: card.releaseInfo) else { return false }
        switch self {
        case .any: return true
        case .y2020s: return year >= 2020
        case .y2010s: return (2010...2019).contains(year)
        case .y2000s: return (2000...2009).contains(year)
        case .classic: return year < 2000
        }
    }

    private static let yearRegex = try? NSRegularExpression(pattern: #"(19|20)\d{2}"#)

    static func releaseYear(from releaseInfo: String?) -> Int? {
        guard let text = releaseInfo, !text.isEmpty, let regex = Self.yearRegex else { return nil }
        let nsRange = NSRange(text.startIndex..., in: text)
        guard let match = regex.firstMatch(in: text, range: nsRange),
              let range = Range(match.range, in: text) else { return nil }
        return Int(text[range])
    }
}

enum DiscoverMinRating: String, CaseIterable, Identifiable {
    case any = ""
    case seven = "7"
    case eight = "8"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .any: PolarL10n.string("apple_browse.anyRating", defaultValue: "Any Rating")
        case .seven: PolarL10n.string("apple_browse.ratingSevenPlus", defaultValue: "7.0+")
        case .eight: PolarL10n.string("apple_browse.ratingEightPlus", defaultValue: "8.0+")
        }
    }

    var threshold: Double? {
        switch self {
        case .any: nil
        case .seven: 7.0
        case .eight: 8.0
        }
    }

    func matches(card: Card) -> Bool {
        guard let threshold else { return true }
        guard let raw = card.rating, let value = Self.parsedScore(raw) else { return false }
        return value >= threshold
    }

    private static func parsedScore(_ raw: String) -> Double? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        if trimmed.hasSuffix("%") {
            let numberPart = trimmed.dropLast().trimmingCharacters(in: .whitespaces)
            guard let percent = Double(numberPart), percent.isFinite else { return nil }
            return percent / 10.0
        }
        guard let value = Double(trimmed), value.isFinite else { return nil }
        return value > 10.0 ? value / 10.0 : value
    }
}

// MARK: - Discover Tab (Unified Browse Header, Editorial Hero/Billboard & Filtered Grid)

struct DiscoverView: View {
    @Bindable var model: AppModel
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarToast) private var polarToast
    @Environment(\.layoutDirection) private var layoutDirection
    @Environment(\.polarL10n) private var polarL10n

    @State private var contentType = "movie"
    @State private var catalogId = "trending"
    @State private var selectedAddonCatalog: AddonCatalogInfo? = nil
    @State private var selectedGenre: String? = nil
    @State private var era: DiscoverEra = .any
    @State private var minRating: DiscoverMinRating = .any
    @State private var showingCategories = false

    @State private var heroCard: Card?
    @State private var loadingHero = true
    @State private var heroError: String?
    @State private var loadedHeroScopeKey = ""
    @State private var activeTint: ArtTint?
    @State private var refreshNonce = 0
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingId: String?
    @State private var pageWidth: CGFloat = 393
    @State private var pageHeight: CGFloat = 852
    @State private var topInset: CGFloat = 170
    @State private var scrollChrome = BrowseScrollChromeState()
    @State private var isHeaderCollapsed = false
    @State private var cachedCatalogsByKind: [String: [CatalogInfo]] = [:]
    @State private var cachedGenresByKind: [String: [String]] = [:]
    @State private var prefetchedHeroMeta: [String: Title] = [:]
    @State private var prefetchedHeroRatings: [String: TitleRatings] = [:]
    @State private var heroPrefetchTask: Task<Void, Never>?
    @Namespace private var chipGlass

    private static let fallbackGenres = [
        "Action", "Adventure", "Animation", "Comedy", "Crime",
        "Documentary", "Drama", "Fantasy", "Horror", "Mystery",
        "Romance", "Sci-Fi", "Thriller",
    ]

    init(model: AppModel) {
        self.model = model
        let key = BrowseHeroSessionCache.key(contentType: "movie", genre: nil, model: model)
        if let cached = BrowseHeroSessionCache.entry(for: key) {
            _heroCard = State(initialValue: cached.card)
            _loadingHero = State(initialValue: false)
            _loadedHeroScopeKey = State(initialValue: key)
            _activeTint = State(initialValue: cached.tint)
            if let meta = cached.meta {
                _prefetchedHeroMeta = State(initialValue: [cached.card.id: meta])
            }
            if let ratings = cached.ratings {
                _prefetchedHeroRatings = State(initialValue: [cached.card.id: ratings])
            }
        }
    }

    private var heroScopeKey: String {
        BrowseHeroSessionCache.key(contentType: contentType, genre: selectedGenre, model: model)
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

    private var contentGutter: CGFloat {
        isRegular ? 26 : 12
    }

    private var heroHorizontalInset: CGFloat {
        if usesBillboardHero { return isPhoneLandscape ? 16 : 26 }
        return 24
    }

    private var catalogs: [CatalogInfo] {
        cachedCatalogsByKind[contentType] ?? []
    }

    private var addonCatalogsForType: [AddonCatalogInfo] {
        model.addonCatalogs.filter { $0.kind == contentType }
    }

    private var genres: [String] {
        if let addon = selectedAddonCatalog {
            return addon.genres
        }
        return cachedGenresByKind[contentType] ?? Self.fallbackGenres
    }

    private func refreshCachedCatalogsAndGenres() async {
        guard let client = model.client else {
            cachedCatalogsByKind = [:]
            cachedGenresByKind = ["movie": Self.fallbackGenres, "series": Self.fallbackGenres]
            return
        }
        let result = await Task.detached(priority: .userInitiated) {
            let movieCatalogs = client.discoverCatalogs(kind: "movie")
            let seriesCatalogs = client.discoverCatalogs(kind: "series")
            let movieGenres = client.browseGenres(kind: "movie")
            let seriesGenres = client.browseGenres(kind: "series")
            return (movieCatalogs, seriesCatalogs, movieGenres, seriesGenres)
        }.value
        guard !Task.isCancelled else { return }
        cachedCatalogsByKind = [
            "movie": result.0,
            "series": result.1,
        ]
        cachedGenresByKind = [
            "movie": result.2.isEmpty ? Self.fallbackGenres : result.2,
            "series": result.3.isEmpty ? Self.fallbackGenres : result.3,
        ]
    }

    private var currentCatalogTitle: String {
        if let addon = selectedAddonCatalog {
            return addon.title
        }
        if let cat = catalogs.first(where: { $0.id == catalogId }) {
            return PolarCatalogL10n.catalogTitle(cat)
        }
        return L10n.Browse.trending
    }

    private var hasNonDefaultRefinement: Bool {
        selectedAddonCatalog != nil || catalogId != "trending" || era != .any || minRating != .any
    }

    private var activeRefinementCount: Int {
        var count = 0
        if selectedAddonCatalog != nil || catalogId != "trending" { count += 1 }
        if era != .any { count += 1 }
        if minRating != .any { count += 1 }
        return count
    }

    private var heroHeight: CGFloat {
        if usesBillboardHero {
            let contentWidth = max(320, pageWidth - heroHorizontalInset * 2)
            let ideal = (contentWidth / 2.353).rounded()
            if isRegular {
                return max(330, min(ideal, (pageHeight * 0.60).rounded()))
            } else {
                let landscapeCap = min(226, max(176, (pageHeight - 104).rounded()))
                return min(max(176, ideal), landscapeCap)
            }
        }
        let width = min(pageWidth, 560) - 48
        let portraitHeight = max(300, (width * 498 / 345).rounded())
        return min(portraitHeight, max(280, (pageHeight * 0.72).rounded()))
    }

    private var editorialShelves: [Shelf] {
        let label = contentType == "movie" ? "Movies" : "Shows"
        if let genre = selectedGenre {
            return [
                Shelf(key: "disc:\(contentType):popular:\(genre)", kind: .catalog, contentType: contentType, catalogId: "popular", genre: genre, seedId: nil, title: "Popular \(genre) \(label)", shape: .poster),
                Shelf(key: "disc:\(contentType):top:\(genre)", kind: .catalog, contentType: contentType, catalogId: "top_rated", genre: genre, seedId: nil, title: "Top Rated \(genre) \(label)", shape: .poster),
                Shelf(key: "disc:\(contentType):new:\(genre)", kind: .catalog, contentType: contentType, catalogId: "new", genre: genre, seedId: nil, title: "New \(genre) Releases", shape: .poster),
            ]
        }
        return [
            Shelf(key: "disc:\(contentType):trending", kind: .catalog, contentType: contentType, catalogId: "trending", genre: nil, seedId: nil, title: "Trending \(label)", shape: .poster),
            Shelf(key: "disc:\(contentType):popular", kind: .catalog, contentType: contentType, catalogId: "popular", genre: nil, seedId: nil, title: "Popular \(label)", shape: .poster),
            Shelf(key: "disc:\(contentType):new", kind: .catalog, contentType: contentType, catalogId: "new", genre: nil, seedId: nil, title: "New Releases", shape: .poster),
            Shelf(key: "disc:\(contentType):top_rated", kind: .catalog, contentType: contentType, catalogId: "top_rated", genre: nil, seedId: nil, title: "Critically Acclaimed", shape: .poster),
            Shelf(key: "disc:\(contentType):gems", kind: .catalog, contentType: contentType, catalogId: "gems", genre: nil, seedId: nil, title: "Hidden Gems", shape: .poster),
            Shelf(key: "disc:\(contentType):classics", kind: .catalog, contentType: contentType, catalogId: "classics", genre: nil, seedId: nil, title: "Classics", shape: .poster),
        ]
    }

    var body: some View {
        Group {
            if hasNonDefaultRefinement {
                filteredGridBody
            } else {
                editorialScrollView
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size in
            pageWidth = size.width
            pageHeight = size.height
        }
        .overlay(alignment: .top) {
            if !isRegular {
                PolarCollapsingBrowseHeader(
                    isCollapsed: isHeaderCollapsed,
                    scrollChrome: scrollChrome,
                    minBackdropFill: hasNonDefaultRefinement ? 0.92 : 0,
                    tint: hasNonDefaultRefinement ? nil : activeTint,
                    singleRow: isPhoneLandscape,
                    leading: {
                        Text(L10n.Nav.discover)
                            .polarText(isPhoneLandscape ? .section : .pageTitle)
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                            .accessibilityAddTraits(.isHeader)
                    },
                    trailing: {
                        HStack(spacing: isPhoneLandscape ? 2 : 4) {
                            filterMenuButton
                            DiscoverProfileAvatarMenu(model: model)
                        }
                    },
                    pills: {
                        topChipsRow
                    }
                )
            }
        }
        .navigationTitle(L10n.Nav.discover)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(isRegular ? .visible : .hidden, for: .navigationBar)
        .toolbar {
            if isRegular {
                ToolbarItem(placement: .topBarTrailing) {
                    filterMenuButton
                }
                ToolbarItem(placement: .topBarTrailing) {
                    DiscoverProfileAvatarMenu(model: model, inToolbar: true)
                }
            }
        }
        .task(id: "\(model.client != nil)|\(model.indexSource)|\(model.settings.language)|\(model.accountStatus.activeProfileId ?? "")|\(model.addonsRevision)") {
            clearStaleSelectedAddonCatalogIfNeeded()
            await refreshCachedCatalogsAndGenres()
        }
        .onChange(of: model.addonsRevision) { _, _ in
            clearStaleSelectedAddonCatalogIfNeeded()
        }
        .onReceive(NotificationCenter.default.publisher(for: AppModel.didClearAllCachesNotification)) { _ in
            heroPrefetchTask?.cancel()
            prefetchedHeroMeta = [:]
            prefetchedHeroRatings = [:]
            refreshNonce += 1
            Task { await loadEditorialHero(forceRefresh: true) }
        }
        .onChange(of: hasNonDefaultRefinement) { _, filtered in
            isHeaderCollapsed = false
            scrollChrome.washScrollY = 0
            scrollChrome.headerFill = filtered ? 0.92 : 0
        }
        .fullScreenCover(isPresented: $showingCategories) {
            CategoriesGlassOverlay(
                title: contentType == "movie"
                    ? PolarL10n.string("apple_browse.movieCategories", defaultValue: "Movie Categories")
                    : PolarL10n.string("apple_browse.showCategories", defaultValue: "Show Categories"),
                genres: genres,
                selected: selectedGenre,
                onPick: { genre in
                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui) {
                        selectedGenre = genre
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

    private var filteredGridBody: some View {
        VStack(spacing: 0) {
            if isRegular {
                topChipsRow
                    .padding(.vertical, PolarSpacing.xs)
            }
            CatalogGridContent(
                contentType: contentType,
                catalogId: catalogId,
                genre: selectedGenre,
                seedId: nil,
                addonCatalog: selectedAddonCatalog,
                era: era,
                minRating: minRating,
                model: model,
                topContentMargin: browseHeaderHeight,
                topIndicatorMargin: browseHeaderIndicatorInset,
                includeHeaderScrollProbe: !isRegular,
                onQuickPlay: { card in
                    Task { await quickPlay(card) }
                },
                onResetFilters: resetFilters
            )
            .modifier(BrowseHeaderScrollTracker(
                scrollChrome: scrollChrome,
                isCollapsed: $isHeaderCollapsed,
                contentTopInset: $topInset,
                headerExpandedHeight: browseHeaderHeight,
                disableCollapse: isRegular || isPhoneLandscape
            ))
            .modifier(DiscoverSoftScrollEdgeModifier())
        }
    }

    private var editorialScrollView: some View {
        let currentHeroKey = heroScopeKey
        let scopeMatches = loadedHeroScopeKey == currentHeroKey
        let cachedHeroEntry = scopeMatches ? nil : BrowseHeroSessionCache.entry(for: currentHeroKey)
        let visibleHeroCard = scopeMatches ? heroCard : cachedHeroEntry?.card
        let visibleLoadingHero = scopeMatches ? loadingHero : (visibleHeroCard == nil)
        let visibleHeroError = scopeMatches ? heroError : nil
        let visibleTint = scopeMatches ? activeTint : cachedHeroEntry?.tint

        return ScrollView {
            LazyVStack(alignment: .leading, spacing: isRegular ? 24 : 20) {
                if isRegular {
                    topChipsRow
                        .padding(.top, PolarSpacing.xs)
                }

                ZStack {
                    if let card = visibleHeroCard {
                        DiscoverHeroStage(
                            card: card,
                            model: model,
                            genreTag: selectedGenre,
                            isResumable: model.continueWatchingMetaIDs.contains(card.id),
                            isQuickPlaying: quickPlayingId == card.id,
                            isBillboard: usesBillboardHero,
                            isRegular: isRegular,
                            heroWidth: max(280, pageWidth - heroHorizontalInset * 2),
                            heroHeight: heroHeight,
                            prefetchedMeta: scopeMatches ? prefetchedHeroMeta[card.id] : cachedHeroEntry?.meta,
                            prefetchedRatings: scopeMatches ? prefetchedHeroRatings[card.id] : cachedHeroEntry?.ratings,
                            refreshNonce: refreshNonce,
                            onQuickPlay: {
                                Task { await quickPlay(card) }
                            }
                        )
                        .id("\(card.id)|\(usesBillboardHero)")
                        .padding(.horizontal, heroHorizontalInset)
                        .transition(.opacity)
                    } else if visibleLoadingHero {
                        BrowseHeroSkeleton(isBillboard: usesBillboardHero, height: heroHeight)
                            .padding(.horizontal, heroHorizontalInset)
                            .transition(.opacity)
                    } else if let visibleHeroError {
                        PolarErrorState(
                            title: PolarL10n.string("apple_browse.loadDiscoverFailed", defaultValue: "Couldn't Load Discover"),
                            message: visibleHeroError,
                            icon: "wifi.exclamationmark",
                            isRetrying: visibleLoadingHero,
                            onRetry: { Task { await loadEditorialHero() } }
                        )
                        .padding(.horizontal, heroHorizontalInset)
                        .transition(.opacity)
                    }
                }
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: visibleHeroCard?.id)
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: visibleLoadingHero)

                let excluded: Set<String> = visibleHeroCard.map { [$0.id] } ?? []
                ForEach(Array(editorialShelves.enumerated()), id: \.element.key) { shelfIndex, shelf in
                    DiscoverShelfRow(
                        shelf: shelf,
                        model: model,
                        refreshNonce: refreshNonce,
                        showSeeAll: true,
                        excludeIds: excluded,
                        staggerOffset: 3 + shelfIndex * 6,
                        onQuickPlay: { card in
                            Task { await quickPlay(card) }
                        }
                    )
                }
            }
            .padding(.top, isRegular ? 4 : (isPhoneLandscape ? 8 : 10))
            .padding(.bottom, PolarSpacing.xl)
            .background(alignment: .top) {
                BrowseHeaderScrollOffsetProbe()
            }
        }
        .polarImmediateScrollTouches()
        .contentMargins(.top, browseHeaderHeight, for: .scrollContent)
        .contentMargins(.top, browseHeaderIndicatorInset, for: .scrollIndicators)
        .scrollContentBackground(.hidden)
        .background(alignment: .top) {
            ArtTintWashBackdrop(
                scrollChrome: scrollChrome,
                tint: visibleTint,
                reach: max(heroHeight + 260, (pageHeight * 0.78).rounded()),
                overscroll: 260
            )
        }
        .modifier(BrowseHeaderScrollTracker(
            scrollChrome: scrollChrome,
            isCollapsed: $isHeaderCollapsed,
            contentTopInset: $topInset,
            headerExpandedHeight: browseHeaderHeight,
            disableCollapse: isRegular || isPhoneLandscape,
            onScrollYChange: { scrollY in
                let maxReach = max(heroHeight + 260, (pageHeight * 0.78).rounded()) + 64
                let clampedWash = max(-260, min(maxReach, scrollY))
                if abs(clampedWash - scrollChrome.washScrollY) > 0.5 {
                    scrollChrome.washScrollY = clampedWash
                }
            }
        ))
        .modifier(DiscoverSoftScrollEdgeModifier())
        .refreshable {
            refreshNonce += 1
            await loadEditorialHero(forceRefresh: true)
        }
        .task(id: "\(model.client != nil)|\(heroScopeKey)") {
            await loadEditorialHero()
        }
        .task(id: "\(visibleHeroCard?.id ?? "")|\(heroScopeKey)|\(refreshNonce)") {
            guard let cardId = visibleHeroCard?.id, let url = visibleHeroCard?.background ?? visibleHeroCard?.poster else {
                activeTint = nil
                return
            }
            if let extracted = await ArtTintExtractor.shared.tint(for: url) {
                guard !Task.isCancelled, heroCard?.id == cardId, loadedHeroScopeKey == heroScopeKey else { return }
                let cacheKey = heroScopeKey
                BrowseHeroSessionCache.updateTint(extracted, for: cacheKey)
                if activeTint != extracted {
                    withAnimation(reduceMotion ? PolarMotion.reduced : .easeInOut(duration: 0.9)) {
                        activeTint = extracted
                    }
                }
            }
        }
    }

    private var filterMenuButton: some View {
        let dotOffsetX: CGFloat = layoutDirection == .rightToLeft ? 8 : -8
        return Menu {
            Section(PolarL10n.string("apple_browse.catalogSection", defaultValue: "Catalog")) {
                ForEach(catalogs, id: \.id) { cat in
                    let catTitle = PolarCatalogL10n.catalogTitle(cat)
                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            selectedAddonCatalog = nil
                            catalogId = cat.id
                        }
                    } label: {
                        if selectedAddonCatalog == nil && catalogId == cat.id {
                            Label(catTitle, systemImage: "checkmark")
                        } else {
                            Text(catTitle)
                        }
                    }
                }
            }

            if !addonCatalogsForType.isEmpty {
                Section(L10n.Settings.Section.addons) {
                    ForEach(addonCatalogsForType, id: \.self) { addon in
                        let label = addon.title.localizedCaseInsensitiveContains(addon.addonName) || addon.addonName.isEmpty
                            ? addon.title
                            : "\(addon.title) (\(addon.addonName))"
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                selectedAddonCatalog = addon
                                if let g = selectedGenre, !addon.genres.contains(g) {
                                    selectedGenre = nil
                                }
                            }
                        } label: {
                            if selectedAddonCatalog == addon {
                                Label(label, systemImage: "checkmark")
                            } else {
                                Text(label)
                            }
                        }
                    }
                }
            }

            Picker(PolarL10n.string("apple_browse.era", defaultValue: "Era"), selection: $era) {
                ForEach(DiscoverEra.allCases) { opt in
                    Text(opt.label).tag(opt)
                }
            }

            Picker(PolarL10n.string("apple_browse.minimumRating", defaultValue: "Minimum Rating"), selection: $minRating) {
                ForEach(DiscoverMinRating.allCases) { opt in
                    Text(opt.label).tag(opt)
                }
            }

            if hasNonDefaultRefinement || selectedGenre != nil {
                Divider()
                Button(PolarL10n.string("apple_browse.resetFilters", defaultValue: "Reset Filters"), role: .destructive) {
                    resetFilters()
                }
            }
        } label: {
            ZStack(alignment: .topTrailing) {
                Image(systemName: hasNonDefaultRefinement ? "line.3.horizontal.decrease.circle.fill" : "slider.horizontal.3")
                    .font(.polar(21, weight: .regular, relativeTo: .title3))
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
                if hasNonDefaultRefinement {
                    Circle()
                        .fill(accent)
                        .frame(width: 7, height: 7)
                        .offset(x: dotOffsetX, y: 10)
                        .accessibilityHidden(true)
                }
            }
        }
        .accessibilityLabel(
            hasNonDefaultRefinement
                ? PolarL10n.format(
                    "apple_browse.a11yFilterAndSortActive",
                    defaultValue: "Filter and Sort, %1$lld active",
                    Int64(activeRefinementCount)
                )
                : PolarL10n.string("apple_browse.a11yFilterAndSort", defaultValue: "Filter and Sort")
        )
    }

    private var topChipsRow: some View {
        let hasClearableFilters = selectedGenre != nil || hasNonDefaultRefinement
        let localizedSelectedGenre = selectedGenre.map(PolarCatalogL10n.genreLabel)
        return ScrollView(.horizontal, showsIndicators: false) {
            PolarGlassChipGroup {
                if hasClearableFilters {
                    PolarGlassChip(active: false, square: true, glassID: ("clear", chipGlass), action: {
                        resetFilters()
                    }) {
                        Image(systemName: "xmark")
                            .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                    }
                    .accessibilityLabel(PolarL10n.string("apple_browse.clearFilters", defaultValue: "Clear filters"))
                }

                PolarGlassChip(active: contentType == "movie", glassID: ("movies", chipGlass), action: {
                    switchContentType("movie")
                }) {
                    Text(L10n.Nav.movies)
                        .lineLimit(1)
                }
                .accessibilityIdentifier("Movies")

                PolarGlassChip(active: contentType == "series", glassID: ("shows", chipGlass), action: {
                    switchContentType("series")
                }) {
                    Text(PolarL10n.string("apple_browse.shows", defaultValue: "Shows"))
                        .lineLimit(1)
                }
                .accessibilityIdentifier("Shows")

                PolarGlassChip(active: selectedGenre != nil, glassID: ("categories", chipGlass), action: {
                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick) {
                        showingCategories = true
                    }
                }) {
                    Text(localizedSelectedGenre ?? PolarL10n.string("apple_browse.categories", defaultValue: "Categories"))
                        .lineLimit(1)
                        .contentTransition(.interpolate)
                    Image(systemName: "chevron.down")
                        .font(.polar(11, weight: .bold, relativeTo: .caption2))
                }
                .accessibilityLabel(
                    localizedSelectedGenre.map {
                        PolarL10n.format("apple_browse.a11yCategorySelected", defaultValue: "Category: %1$@", $0)
                    } ?? PolarL10n.string("apple_browse.categories", defaultValue: "Categories")
                )
                .accessibilityHint(PolarL10n.string("apple_browse.a11yChooseCategoryHint", defaultValue: "Choose a category"))

                if let addon = selectedAddonCatalog {
                    PolarGlassChip(active: true, glassID: ("catalog", chipGlass), action: {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            selectedAddonCatalog = nil
                        }
                    }) {
                        Text(addon.title)
                            .lineLimit(1)
                        Image(systemName: "xmark")
                            .font(.polar(11, weight: .bold, relativeTo: .caption2))
                    }
                    .accessibilityLabel(
                        PolarL10n.format("apple_browse.a11yRemoveCatalogFilter", defaultValue: "Remove catalog filter %1$@", addon.title)
                    )
                } else if catalogId != "trending" {
                    PolarGlassChip(active: true, glassID: ("catalog", chipGlass), action: {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            catalogId = "trending"
                        }
                    }) {
                        Text(currentCatalogTitle)
                            .lineLimit(1)
                        Image(systemName: "xmark")
                            .font(.polar(11, weight: .bold, relativeTo: .caption2))
                    }
                    .accessibilityLabel(
                        PolarL10n.format("apple_browse.a11yRemoveCatalogFilter", defaultValue: "Remove catalog filter %1$@", currentCatalogTitle)
                    )
                }

                if era != .any {
                    PolarGlassChip(active: true, glassID: ("era", chipGlass), action: {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            era = .any
                        }
                    }) {
                        Text(era.label)
                            .lineLimit(1)
                        Image(systemName: "xmark")
                            .font(.polar(11, weight: .bold, relativeTo: .caption2))
                    }
                    .accessibilityLabel(
                        PolarL10n.format("apple_browse.a11yRemoveEraFilter", defaultValue: "Remove era filter %1$@", era.label)
                    )
                }

                if minRating != .any {
                    PolarGlassChip(active: true, glassID: ("rating", chipGlass), action: {
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                            minRating = .any
                        }
                    }) {
                        Text(PolarL10n.format("apple_browse.ratedFilterChip", defaultValue: "%1$@ Rated", minRating.label))
                            .monospacedDigit()
                            .lineLimit(1)
                        Image(systemName: "xmark")
                            .font(.polar(11, weight: .bold, relativeTo: .caption2))
                    }
                    .accessibilityLabel(
                        PolarL10n.format("apple_browse.a11yRemoveMinRatingFilter", defaultValue: "Remove minimum rating filter %1$@", minRating.label)
                    )
                }
            }
            .fixedSize(horizontal: true, vertical: false)
            .padding(.horizontal, isPhoneLandscape ? 4 : contentGutter)
            .padding(.vertical, 4)
        }
        .scrollClipDisabled(!isPhoneLandscape)
        .polarImmediateScrollTouches()
        .id(polarL10n.layoutDirection)
        .sensoryFeedback(.selection, trigger: contentType)
        .sensoryFeedback(.selection, trigger: selectedGenre)
        .sensoryFeedback(.selection, trigger: era)
        .sensoryFeedback(.selection, trigger: minRating)
    }

    private func switchContentType(_ next: String) {
        guard next != contentType else { return }
        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
            contentType = next
            if let addon = selectedAddonCatalog, addon.kind != next {
                selectedAddonCatalog = nil
            }
            if let g = selectedGenre, !genres.contains(g) {
                selectedGenre = nil
            }
            if !catalogs.isEmpty && !catalogs.contains(where: { $0.id == catalogId }) {
                catalogId = catalogs.first?.id ?? "trending"
            }
        }
    }

    private func clearStaleSelectedAddonCatalogIfNeeded() {
        if let selected = selectedAddonCatalog, !model.addonCatalogs.contains(selected) {
            withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick) {
                selectedAddonCatalog = nil
            }
        }
    }

    private func resetFilters() {
        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
            selectedAddonCatalog = nil
            selectedGenre = nil
            era = .any
            minRating = .any
            catalogId = "trending"
        }
    }

    private func quickPlay(_ card: Card) async {
        guard quickPlayingId == nil else { return }
        quickPlayingId = card.id
        defer { quickPlayingId = nil }
        quickPlayRequest = await polarQuickPlayRequest(for: card, model: model)
    }

    private func loadEditorialHero(forceRefresh: Bool = false) async {
        let heroKey = heroScopeKey
        let scopeChanged = loadedHeroScopeKey != heroKey
        if scopeChanged {
            heroPrefetchTask?.cancel()
            heroCard = nil
            activeTint = nil
            prefetchedHeroMeta = [:]
            prefetchedHeroRatings = [:]
            heroError = nil
            loadingHero = true
            loadedHeroScopeKey = heroKey
        } else if forceRefresh {
            heroPrefetchTask?.cancel()
            prefetchedHeroMeta = [:]
            prefetchedHeroRatings = [:]
            BrowseHeroSessionCache.remove(for: heroKey)
        }

        if !forceRefresh, let cached = BrowseHeroSessionCache.entry(for: heroKey) {
            if heroCard?.id != cached.card.id || loadingHero {
                withAnimation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion)) {
                    heroCard = cached.card
                    if let tint = cached.tint {
                        activeTint = tint
                    }
                    loadingHero = false
                    heroError = nil
                }
            }
            if let meta = cached.meta, prefetchedHeroMeta[cached.card.id] == nil {
                prefetchedHeroMeta[cached.card.id] = meta
            }
            if let ratings = cached.ratings, prefetchedHeroRatings[cached.card.id] == nil {
                prefetchedHeroRatings[cached.card.id] = ratings
            }
        }

        guard let client = model.client else { return }
        let viewing = ViewingLimit.active(for: model)
        if heroCard == nil {
            loadingHero = true
        }
        heroError = nil
        do {
            let cat = selectedGenre != nil ? "popular" : "trending"
            let fetched = try await client.catalog(kind: contentType, id: cat, skip: 0, genre: selectedGenre)
            let withArt = fetched.filter { $0.background != nil || $0.poster != nil }
            let allowed = await ViewingLimitCertificationResolver.shared.filterCards(withArt, limit: viewing, client: client)
            guard !Task.isCancelled else { return }
            let nextHero = allowed.first
            if let nextHero {
                if forceRefresh {
                    BrowseHeroSessionCache.store(
                        BrowseHeroSessionCache.Entry(card: nextHero, tint: nil, meta: nil, ratings: nil),
                        for: heroKey
                    )
                } else {
                    let existing = BrowseHeroSessionCache.entry(for: heroKey)
                    let preservedTint = existing?.card.id == nextHero.id ? existing?.tint : nil
                    let preservedMeta = prefetchedHeroMeta[nextHero.id] ?? (existing?.card.id == nextHero.id ? existing?.meta : nil)
                    let preservedRatings = prefetchedHeroRatings[nextHero.id] ?? (existing?.card.id == nextHero.id ? existing?.ratings : nil)
                    BrowseHeroSessionCache.store(
                        BrowseHeroSessionCache.Entry(card: nextHero, tint: preservedTint, meta: preservedMeta, ratings: preservedRatings),
                        for: heroKey
                    )
                }
            } else {
                BrowseHeroSessionCache.remove(for: heroKey)
            }
            withAnimation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion)) {
                heroCard = nextHero
                if nextHero == nil {
                    activeTint = nil
                }
                loadingHero = false
            }
            if let nextHero {
                prefetchHeroResources(for: nextHero, cacheKey: heroKey)
            }
        } catch {
            if !Task.isCancelled {
                withAnimation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion)) {
                    if heroCard == nil {
                        heroError = error.localizedDescription
                    }
                    loadingHero = false
                }
            }
        }
    }

    private func prefetchHeroResources(for card: Card, cacheKey: String) {
        let artPixelSize = usesBillboardHero ? 1600 : 1200
        let artURL = card.background ?? card.poster
        let logoURL = (card.logo?.isEmpty == false) ? card.logo : nil
        let isBillboard = usesBillboardHero
        let needsLogo = (card.logo ?? "").isEmpty
        let fetchRatings = model.settings.ratingsEnabled && model.settings.ratingsOnHero && card.id.hasPrefix("tt")
        let client = model.client

        heroPrefetchTask?.cancel()
        heroPrefetchTask = Task(priority: .utility) {
            if let artURL {
                await ImagePipeline.shared.prefetch(urls: [artURL], maxPixelSize: artPixelSize)
            }
            if let logoURL {
                await ImagePipeline.shared.prefetch(urls: [logoURL], maxPixelSize: 640)
            }
            guard let client, !Task.isCancelled else { return }
            let needsMetaFetch = (isBillboard || needsLogo) && prefetchedHeroMeta[card.id] == nil
            let needsRatingsFetch = fetchRatings && prefetchedHeroRatings[card.id] == nil
            async let metaTask: Title? = needsMetaFetch
                ? (try? await client.meta(kind: card.kind, id: card.id))
                : nil
            async let ratingsTask: TitleRatings? = needsRatingsFetch
                ? await client.ratings(imdbId: card.id, kind: card.kind)
                : nil
            let (meta, ratings) = await (metaTask, ratingsTask)
            guard !Task.isCancelled else { return }
            if let meta {
                prefetchedHeroMeta[card.id] = meta
                if let fetchedLogo = meta.card.logo, !fetchedLogo.isEmpty {
                    await ImagePipeline.shared.prefetch(urls: [fetchedLogo], maxPixelSize: 640)
                }
            }
            if let ratings {
                prefetchedHeroRatings[card.id] = ratings
            }
            if meta != nil || ratings != nil {
                BrowseHeroSessionCache.updateMeta(meta, ratings: ratings, for: cacheKey)
            }
        }
    }
}

// MARK: - Profile Avatar Menu

/// 28pt r6 profile avatar glyph inside a 44×44pt bare hit target (32×32 in iPad toolbars),
/// with locked-secrets indicator dot, opening Profiles & Settings.
private struct DiscoverProfileAvatarMenu: View {
    @Bindable var model: AppModel
    var inToolbar: Bool = false

    @Environment(\.layoutDirection) private var layoutDirection

    var body: some View {
        let dotOffsetX: CGFloat = (layoutDirection == .rightToLeft ? 1 : -1) * (inToolbar ? 1 : 6)
        Button {
            PolarHaptics.selection()
            model.showingProfileSwitcher = true
        } label: {
            ZStack(alignment: .topTrailing) {
                ProfileAvatarView(
                    avatarID: model.activeProfile?.avatar,
                    name: model.activeProfile?.name ?? L10n.Account.guestMode,
                    size: 28,
                    showBorder: false,
                    cornerRadius: 6
                )
                .polarProfileAvatarAnchor(for: .discover)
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
        .buttonStyle(PolarIconPressStyle())
        .accessibilityLabel(
            model.activeProfile.map {
                PolarL10n.format("apple_browse.a11yProfileAndSettingsNamed", defaultValue: "%1$@, Profile and Settings", $0.name)
            } ?? PolarL10n.string("apple_browse.a11yProfileAndSettings", defaultValue: "Profile and Settings")
        )
    }
}

private struct DiscoverSoftScrollEdgeModifier: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 26.0, *) {
            content.scrollEdgeEffectStyle(.soft, for: .top)
        } else {
            content
        }
    }
}

// MARK: - Editorial Hero Stage (Phone Portrait r16 + iPad/Landscape Widescreen Billboard r12)

private struct DiscoverHeroStage: View {
    let card: Card
    @Bindable var model: AppModel
    var genreTag: String? = nil
    var isResumable: Bool = false
    var isQuickPlaying: Bool = false
    let isBillboard: Bool
    let isRegular: Bool
    let heroWidth: CGFloat
    let heroHeight: CGFloat
    var prefetchedMeta: Title? = nil
    var prefetchedRatings: TitleRatings? = nil
    var refreshNonce: Int = 0
    let onQuickPlay: () -> Void

    @Environment(\.titleDrawer) private var drawer
    @Environment(\.motionReduced) private var reduceMotion
    @State private var hapticCount = 0
    @State private var isCardPressed = false
    @State private var box = ScreenFrameBox()
    @State private var heroRatings: TitleRatings?
    @State private var heroRatingsScopeKey: String?
    @State private var billboardMeta: Title?
    @State private var billboardMetaScopeKey: String?

    private var cornerRadius: CGFloat {
        isBillboard ? PolarRadii.billboard : PolarRadii.heroCard
    }

    private var currentRatingsScopeKey: String {
        "\(card.id)|\(refreshNonce)"
    }

    private var currentMetaScopeKey: String {
        "\(card.id)|\(model.indexSource)|\(model.settings.language)|\(refreshNonce)"
    }

    private var effectiveMeta: Title? {
        if let prefetchedMeta { return prefetchedMeta }
        return billboardMetaScopeKey == currentMetaScopeKey ? billboardMeta : nil
    }

    private var effectiveRatings: TitleRatings? {
        if let prefetchedRatings { return prefetchedRatings }
        return heroRatingsScopeKey == currentRatingsScopeKey ? heroRatings : nil
    }

    private var resolvedArtURL: String? {
        if isBillboard {
            return effectiveMeta?.card.background ?? card.background ?? card.poster
        }
        return card.background ?? card.poster
    }

    private var resolvedLogoURL: String? {
        let metaLogo = effectiveMeta?.card.logo
        if let logo = card.logo, !logo.isEmpty { return logo }
        if let metaLogo, !metaLogo.isEmpty { return metaLogo }
        return nil
    }

    private var billboardDescription: String? {
        guard let raw = effectiveMeta?.description?.trimmingCharacters(in: .whitespacesAndNewlines),
              !raw.isEmpty else { return nil }
        return raw
    }

    private var resolvedGenres: [String] {
        if let genreTag, !genreTag.isEmpty { return [genreTag] }
        return Array((effectiveMeta?.genres ?? []).prefix(2))
    }

    private var reservesRatingsSlot: Bool {
        model.settings.ratingsEnabled && model.settings.ratingsOnHero && card.id.hasPrefix("tt")
    }

    var body: some View {
        let artURL = resolvedArtURL
        let playTitle = isResumable ? L10n.Detail.resume : L10n.Detail.play
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)

        ZStack(alignment: isBillboard ? .bottomLeading : .bottom) {
            Button {
                PolarHaptics.impact(.light, intensity: 0.65)
                openDrawer(artURL: artURL)
            } label: {
                Group {
                    if isBillboard {
                        billboardHeroSurface(artURL: artURL)
                    } else {
                        portraitHeroSurface(artURL: artURL)
                    }
                }
                .frame(height: heroHeight)
                .clipShape(shape)
                .overlay(
                    shape.strokeBorder(
                        PolarColors.onArtworkInk.opacity(isBillboard ? 0.18 : 0.22),
                        lineWidth: 1
                    )
                )
                .background(shape.fill(PolarColors.onArtworkCanvas))
                .contentShape(shape)
            }
            .buttonStyle(PolarSharedCardPressStyle(isPressed: $isCardPressed))
            #if os(iOS)
            .contentShape(.hoverEffect, shape)
            .hoverEffect(.highlight)
            #endif
            .accessibilityLabel(card.name)
            .accessibilityHint(PolarL10n.string("apple_browse.openDetails", defaultValue: "Open Details"))

            // Interactive Play / My List buttons mounted as siblings above the hero card Button.
            Group {
                if isBillboard {
                    billboardCTARow(playTitle: playTitle)
                } else {
                    portraitCTARow(playTitle: playTitle)
                }
            }
            .environment(\.colorScheme, .dark)
        }
        .frame(height: heroHeight)
        .contentShape(.contextMenuPreview, shape)
        .contextMenu {
            CardContextMenu(card: card, model: model, onQuickPlay: onQuickPlay)
        }
        .background {
            shape
                .fill(PolarColors.onArtworkCanvas)
                .shadow(color: PolarColors.onArtworkCanvas.opacity(0.36), radius: 12, y: 8)
        }
        .trackScreenFrame(box)
        .scaleEffect(isCardPressed && !reduceMotion ? 0.985 : 1)
        .opacity(isCardPressed ? 0.92 : 1)
        .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.press, value: isCardPressed)
        .accessibilityElement(children: .contain)
        .opacity(box.hidden ? 0 : 1)
        .sensoryFeedback(.impact(flexibility: .soft), trigger: hapticCount)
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
        .task(id: "\(currentMetaScopeKey)|\(isBillboard)|\(prefetchedMeta != nil)") {
            let targetKey = currentMetaScopeKey
            let targetId = card.id
            if billboardMetaScopeKey != targetKey {
                billboardMeta = nil
                billboardMetaScopeKey = nil
            }
            let needsLogo = (card.logo ?? "").isEmpty
            guard prefetchedMeta == nil, (isBillboard || needsLogo), billboardMetaScopeKey != targetKey, let client = model.client else { return }
            if let meta = try? await client.meta(kind: card.kind, id: targetId),
               !Task.isCancelled,
               currentMetaScopeKey == targetKey {
                billboardMeta = meta
                billboardMetaScopeKey = targetKey
            }
        }
    }

    private func portraitHeroSurface(artURL: String?) -> some View {
        ZStack(alignment: .bottom) {
            PolarImage(url: artURL, maxPixelSize: 1200)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()

            LinearGradient(
                stops: [
                    .init(color: .clear, location: 0.42),
                    .init(color: PolarColors.onArtworkCanvas.opacity(0.28), location: 0.64),
                    .init(color: PolarColors.onArtworkCanvas.opacity(0.80), location: 1.00),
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
                .frame(maxWidth: max(220, heroWidth * 0.84), minHeight: 56, maxHeight: 104, alignment: .bottom)

                heroMetadataLine(genres: genreTag.map { [$0] } ?? [])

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

                Color.clear
                    .frame(height: 40)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 16)
            .environment(\.colorScheme, .dark)
        }
        .environment(\.colorScheme, .dark)
    }

    private func portraitCTARow(playTitle: String) -> some View {
        HStack(spacing: 8) {
            playButton(playTitle: playTitle)
            HeroMyListButton(card: card, model: model, height: 40, useSoftHaptic: true)
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 16)
    }

    private func billboardHeroSurface(artURL: String?) -> some View {
        let compact = !isRegular
        let inset: CGFloat = isRegular ? 24 : (heroHeight < 230 ? 12 : 16)
        let availableWidth = max(260, heroWidth - inset * 2)
        let copyMaxWidth = min(availableWidth, max(280, heroWidth * 0.56))
        let logoMaxWidth = min(452, copyMaxWidth)
        let logoMaxHeight: CGFloat = isRegular ? 130 : 54
        let metaResolved = prefetchedMeta != nil || billboardMetaScopeKey == currentMetaScopeKey

        return ZStack(alignment: .bottomLeading) {
            PolarImage(url: artURL, maxPixelSize: 1600)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()

            LinearGradient(
                stops: [
                    .init(color: PolarColors.onArtworkCanvas.opacity(0.62), location: 0.00),
                    .init(color: PolarColors.onArtworkCanvas.opacity(0.36), location: 0.30),
                    .init(color: .clear, location: 0.58),
                ],
                startPoint: .leading,
                endPoint: .trailing
            )
            .allowsHitTesting(false)

            LinearGradient(
                stops: [
                    .init(color: .clear, location: 0.45),
                    .init(color: PolarColors.onArtworkCanvas.opacity(0.56), location: 1.00),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
            .allowsHitTesting(false)

            VStack(alignment: .leading, spacing: compact ? 6 : 12) {
                PolarTitleLogo(
                    logoURL: resolvedLogoURL,
                    backdropURL: artURL,
                    title: card.name,
                    spot: .hero,
                    maxHeight: logoMaxHeight,
                    alignment: .leading,
                    fallbackFont: .polar(isRegular ? 48 : 26, weight: .heavy, relativeTo: .largeTitle)
                )
                .frame(
                    maxWidth: logoMaxWidth,
                    minHeight: isRegular ? 68 : 38,
                    maxHeight: logoMaxHeight,
                    alignment: .bottomLeading
                )

                heroMetadataLine(genres: resolvedGenres)
                    .frame(maxWidth: copyMaxWidth, alignment: .leading)

                if reservesRatingsSlot {
                    ZStack(alignment: .leading) {
                        if let ratings = effectiveRatings {
                            RatingPillsRow(ratings: ratings, settings: model.settings, onArtwork: true)
                                .frame(maxWidth: copyMaxWidth, alignment: .leading)
                                .transition(.opacity)
                        }
                    }
                    .frame(minHeight: 24, alignment: .leading)
                    .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: effectiveRatings != nil)
                }

                if heroHeight >= 290, (!metaResolved || billboardDescription != nil) {
                    ZStack(alignment: .topLeading) {
                        if let description = billboardDescription {
                            Text(description)
                                .polarText(.body)
                                .foregroundStyle(PolarColors.onArtworkSecondary)
                                .lineLimit(3)
                                .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                                .frame(maxWidth: copyMaxWidth, alignment: .leading)
                                .transition(.opacity)
                        }
                    }
                    .frame(minHeight: 42, alignment: .topLeading)
                    .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: billboardDescription != nil)
                }

                Color.clear
                    .frame(height: 42)
            }
            .frame(maxWidth: min(availableWidth, max(copyMaxWidth, 482)), alignment: .leading)
            .padding(inset)
            .environment(\.colorScheme, .dark)
        }
        .environment(\.colorScheme, .dark)
    }

    private func billboardCTARow(playTitle: String) -> some View {
        let inset: CGFloat = isRegular ? 24 : (heroHeight < 230 ? 12 : 16)
        let availableWidth = max(260, heroWidth - inset * 2)

        return HStack(spacing: 10) {
            playButton(playTitle: playTitle)
                .frame(maxWidth: 236)
            HeroMyListButton(card: card, model: model, height: 40, maxWidth: 236, useSoftHaptic: true)
        }
        .frame(maxWidth: min(availableWidth, 482), alignment: .leading)
        .padding(inset)
    }

    private func heroMetadataLine(genres: [String]) -> some View {
        HStack(spacing: 7) {
            Text(PolarCatalogL10n.mediaKindLabel(card.kind))
                .fontWeight(.bold)
            ForEach(genres, id: \.self) { g in
                Text("•")
                    .font(.polar(9, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.onArtworkTertiary)
                Text(PolarCatalogL10n.genreLabel(g))
            }
            if let year = card.releaseInfo, !year.isEmpty {
                Text("•")
                    .font(.polar(9, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.onArtworkTertiary)
                Text(year)
                    .monospacedDigit()
            }
            if model.settings.ratingsEnabled, model.settings.ratingsImdb, let rating = card.rating, !rating.isEmpty {
                Text("•")
                    .font(.polar(9, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.onArtworkTertiary)
                HStack(spacing: 3) {
                    Image(systemName: "star.fill")
                        .font(.polar(10, weight: .bold, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.imdbGold)
                    Text(rating)
                        .fontWeight(.semibold)
                        .monospacedDigit()
                }
            }
        }
        .polarText(.meta)
        .foregroundStyle(PolarColors.onArtworkInk.opacity(0.92))
        .lineLimit(1)
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
    }

    private func playButton(playTitle: String) -> some View {
        PolarHeroGlassButton(prominent: true, height: 40, action: {
            hapticCount += 1
            onQuickPlay()
        }) {
            if isQuickPlaying {
                ProgressView()
                    .controlSize(.small)
                    .tint(PolarColors.onArtworkPillInk)
            } else {
                Image(systemName: "play.fill")
                    .font(.polar(15, weight: .bold, relativeTo: .subheadline))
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
    }

    private func openDrawer(artURL: String?) {
        let frame = box.frame
        let origin = frame.width > 1
            ? TitleDrawerOrigin(frame: frame, imageURL: artURL, cornerRadius: cornerRadius, box: box)
            : nil
        drawer?.open(card: card, origin: origin)
    }
}

// MARK: - Editorial Shelf Row (PolarSectionHeader 20pt Bold + Inline Chevron, iPad 26pt Gutters)

private struct DiscoverShelfRow: View {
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

    private var posterWidth: CGFloat {
        isRegular ? 164 : cardStyle.posterWidth
    }

    private var cardSpacing: CGFloat {
        isRegular ? 16 : 8
    }

    private var cacheKey: String {
        BrowseShelfSessionCache.key(shelfKey: shelf.key, model: model)
    }

    var body: some View {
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
                    sectionHeader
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
                                HStack(alignment: .top, spacing: cardSpacing) {
                                    ForEach(0..<5, id: \.self) { idx in
                                        BrowsePosterCardSkeleton(
                                            cardStyle: cardStyle,
                                            width: posterWidth,
                                            staggerIndex: staggerOffset + idx
                                        )
                                    }
                                }
                                .padding(.horizontal, gutter)
                            }
                            .scrollDisabled(true)
                            .id(polarL10n.layoutDirection)
                            .transition(.opacity)
                        } else {
                            ScrollView(.horizontal, showsIndicators: false) {
                                LazyHStack(alignment: .top, spacing: cardSpacing) {
                                    ForEach(sourceCards, id: \.id) { card in
                                        TitleDrawerButton(
                                            card: card,
                                            imageURL: card.poster ?? card.background,
                                            cornerRadius: PolarRadii.poster
                                        ) {
                                            SavedStatePosterCard(
                                                card: card,
                                                model: model
                                            )
                                            .frame(width: posterWidth)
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
            let artURLs = fetchedAllowed.prefix(10).compactMap { $0.poster ?? $0.background }
            if !artURLs.isEmpty {
                await ImagePipeline.shared.prefetch(urls: artURLs, maxPixelSize: 640)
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

    @ViewBuilder
    private var sectionHeader: some View {
        let shelfTitle = PolarCatalogL10n.shelfTitle(shelf)
        if showSeeAll, shelf.kind == .catalog {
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
            .buttonStyle(PosterPressStyle())
            .accessibilityAddTraits(.isHeader)
            .accessibilityHint(
                PolarL10n.format("apple_browse.a11yShowsAll", defaultValue: "Shows all %1$@", shelfTitle)
            )
        } else {
            PolarSectionHeader(shelfTitle)
        }
    }
}

// MARK: - Section / Genre / Catalog Destination

struct CatalogGridView: View {
    let destination: CatalogDestination
    @Bindable var model: AppModel

    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarAccent) private var accent
    @Environment(\.layoutDirection) private var layoutDirection
    @Environment(\.polarL10n) private var polarL10n
    @State private var era: DiscoverEra = .any
    @State private var minRating: DiscoverMinRating = .any
    @Namespace private var gridChipGlass

    private var hasRefinements: Bool {
        era != .any || minRating != .any
    }

    private var isRegular: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var gutter: CGFloat {
        isRegular ? 26 : 12
    }

    var body: some View {
        if let initialGenre = destination.genre, destination.seedId == nil {
            NetflixGenreSectionView(
                initialGenre: initialGenre,
                contentType: destination.contentType,
                model: model
            )
        } else {
            VStack(spacing: 0) {
                if hasRefinements {
                    ScrollView(.horizontal, showsIndicators: false) {
                        PolarGlassChipGroup {
                            if era != .any {
                                PolarGlassChip(active: true, glassID: ("grid-era", gridChipGlass), action: {
                                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                                        era = .any
                                    }
                                }) {
                                    Text(era.label)
                                        .lineLimit(1)
                                    Image(systemName: "xmark")
                                        .font(.polar(11, weight: .bold, relativeTo: .caption2))
                                }
                                .accessibilityLabel(
                                    PolarL10n.format("apple_browse.a11yRemoveEraFilter", defaultValue: "Remove era filter %1$@", era.label)
                                )
                            }
                            if minRating != .any {
                                PolarGlassChip(active: true, glassID: ("grid-rating", gridChipGlass), action: {
                                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                                        minRating = .any
                                    }
                                }) {
                                    Text(PolarL10n.format("apple_browse.ratedFilterChip", defaultValue: "%1$@ Rated", minRating.label))
                                        .monospacedDigit()
                                        .lineLimit(1)
                                    Image(systemName: "xmark")
                                        .font(.polar(11, weight: .bold, relativeTo: .caption2))
                                }
                                .accessibilityLabel(
                                    PolarL10n.format("apple_browse.a11yRemoveMinRatingFilter", defaultValue: "Remove minimum rating filter %1$@", minRating.label)
                                )
                            }
                        }
                        .padding(.horizontal, gutter)
                        .padding(.vertical, PolarSpacing.xs)
                    }
                    .scrollClipDisabled(verticalSizeClass != .compact)
                    .polarImmediateScrollTouches()
                    .id(polarL10n.layoutDirection)
                }

                CatalogGridContent(
                    contentType: destination.contentType,
                    catalogId: destination.catalogId,
                    genre: destination.genre,
                    seedId: destination.seedId,
                    era: era,
                    minRating: minRating,
                    model: model,
                    onResetFilters: {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            era = .any
                            minRating = .any
                        }
                    }
                )
            }
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle(PolarCatalogL10n.destinationTitle(destination))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar(.visible, for: .navigationBar)
            .toolbar {
                if destination.seedId == nil {
                    ToolbarItem(placement: .topBarTrailing) {
                        let dotOffsetX: CGFloat = layoutDirection == .rightToLeft ? 8 : -8
                        Menu {
                            Picker(PolarL10n.string("apple_browse.era", defaultValue: "Era"), selection: $era) {
                                ForEach(DiscoverEra.allCases) { opt in
                                    Text(opt.label).tag(opt)
                                }
                            }
                            Picker(PolarL10n.string("apple_browse.minimumRating", defaultValue: "Minimum Rating"), selection: $minRating) {
                                ForEach(DiscoverMinRating.allCases) { opt in
                                    Text(opt.label).tag(opt)
                                }
                            }
                            if hasRefinements {
                                Divider()
                                Button(PolarL10n.string("apple_browse.resetFilters", defaultValue: "Reset Filters"), role: .destructive) {
                                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                        era = .any
                                        minRating = .any
                                    }
                                }
                            }
                        } label: {
                            ZStack(alignment: .topTrailing) {
                                Image(systemName: hasRefinements ? "line.3.horizontal.decrease.circle.fill" : "slider.horizontal.3")
                                    .font(.polar(20, weight: .regular, relativeTo: .title3))
                                    .foregroundStyle(PolarColors.ink)
                                    .frame(width: 44, height: 44)
                                    .contentShape(Rectangle())
                                if hasRefinements {
                                    Circle()
                                        .fill(accent)
                                        .frame(width: 7, height: 7)
                                        .offset(x: dotOffsetX, y: 10)
                                        .accessibilityHidden(true)
                                }
                            }
                        }
                        .accessibilityLabel(PolarL10n.string("apple_browse.a11yFilterCatalog", defaultValue: "Filter catalog"))
                    }
                }
            }
        }
    }
}

/// Genre / Category Section Page: native inline nav bar, ambient art-tint wash from top of screen,
/// centered `PolarGlassChip` category switcher (`minHeight: 44`), portrait/billboard Hero Card, and horizontal shelves.
private struct NetflixGenreSectionView: View {
    let initialGenre: String
    let contentType: String
    @Bindable var model: AppModel

    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarToast) private var polarToast

    @State private var selectedGenre: String
    @State private var showingCategories = false
    @State private var heroCard: Card?
    @State private var loadingHero = true
    @State private var heroError: String?
    @State private var loadedHeroScopeKey = ""
    @State private var activeTint: ArtTint?
    @State private var refreshNonce = 0
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingId: String?
    @State private var pageWidth: CGFloat = 393
    @State private var pageHeight: CGFloat = 852
    @State private var scrollTopInset: CGFloat = 100
    @State private var scrollChrome = BrowseScrollChromeState()
    @State private var isHeaderCollapsed = false
    @State private var cachedGenres: [String] = NetflixGenreSectionView.fallbackGenres
    @State private var prefetchedHeroMeta: [String: Title] = [:]
    @State private var prefetchedHeroRatings: [String: TitleRatings] = [:]
    @State private var heroPrefetchTask: Task<Void, Never>?
    @Namespace private var sectionChipGlass

    private static let fallbackGenres = [
        "Action", "Adventure", "Animation", "Comedy", "Crime",
        "Documentary", "Drama", "Fantasy", "Horror", "Mystery",
        "Romance", "Sci-Fi", "Thriller",
    ]

    init(initialGenre: String, contentType: String, model: AppModel) {
        self.initialGenre = initialGenre
        self.contentType = contentType
        self.model = model
        self._selectedGenre = State(initialValue: initialGenre)
        let key = BrowseHeroSessionCache.key(contentType: contentType, genre: initialGenre, model: model)
        if let cached = BrowseHeroSessionCache.entry(for: key) {
            self._heroCard = State(initialValue: cached.card)
            self._loadingHero = State(initialValue: false)
            self._loadedHeroScopeKey = State(initialValue: key)
            self._activeTint = State(initialValue: cached.tint)
            if let meta = cached.meta {
                self._prefetchedHeroMeta = State(initialValue: [cached.card.id: meta])
            }
            if let ratings = cached.ratings {
                self._prefetchedHeroRatings = State(initialValue: [cached.card.id: ratings])
            }
        }
    }

    private var heroScopeKey: String {
        BrowseHeroSessionCache.key(contentType: contentType, genre: selectedGenre, model: model)
    }

    private var isRegular: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var isPhoneLandscape: Bool {
        !isRegular && (verticalSizeClass == .compact || (pageWidth > pageHeight && pageWidth >= 480))
    }

    private var usesBillboardHero: Bool {
        isRegular || isPhoneLandscape
    }

    private var heroHorizontalInset: CGFloat {
        if usesBillboardHero { return isPhoneLandscape ? 16 : 26 }
        return 24
    }

    private var heroHeight: CGFloat {
        if usesBillboardHero {
            let contentWidth = max(320, pageWidth - heroHorizontalInset * 2)
            let ideal = (contentWidth / 2.353).rounded()
            if isRegular {
                return max(330, min(ideal, (pageHeight * 0.60).rounded()))
            } else {
                let landscapeCap = min(226, max(176, (pageHeight - 104).rounded()))
                return min(max(176, ideal), landscapeCap)
            }
        }
        let width = min(pageWidth, 560) - 48
        let portraitHeight = max(300, (width * 498 / 345).rounded())
        return min(portraitHeight, max(280, (pageHeight * 0.72).rounded()))
    }

    private var availableGenres: [String] {
        cachedGenres
    }

    private func refreshCachedGenres() async {
        guard let client = model.client else {
            cachedGenres = Self.fallbackGenres
            return
        }
        let kind = contentType
        let fetched = await Task.detached(priority: .userInitiated) {
            client.browseGenres(kind: kind)
        }.value
        guard !Task.isCancelled else { return }
        cachedGenres = fetched.isEmpty ? Self.fallbackGenres : fetched
    }

    private var shelves: [Shelf] {
        let primaryLabel = contentType == "movie" ? "Movies" : "Shows"
        let otherType = contentType == "movie" ? "series" : "movie"
        let otherLabel = otherType == "movie" ? "Movies" : "Shows"
        return [
            Shelf(key: "sect:\(contentType):popular:\(selectedGenre)", kind: .catalog, contentType: contentType, catalogId: "popular", genre: selectedGenre, seedId: nil, title: "Popular \(selectedGenre) \(primaryLabel)", shape: .poster),
            Shelf(key: "sect:\(contentType):top:\(selectedGenre)", kind: .catalog, contentType: contentType, catalogId: "top_rated", genre: selectedGenre, seedId: nil, title: "Critically Acclaimed \(selectedGenre)", shape: .poster),
            Shelf(key: "sect:\(contentType):new:\(selectedGenre)", kind: .catalog, contentType: contentType, catalogId: "new", genre: selectedGenre, seedId: nil, title: "New \(selectedGenre) Releases", shape: .poster),
            Shelf(key: "sect:\(otherType):popular:\(selectedGenre)", kind: .catalog, contentType: otherType, catalogId: "popular", genre: selectedGenre, seedId: nil, title: "Popular \(selectedGenre) \(otherLabel)", shape: .poster),
        ]
    }

    var body: some View {
        let currentHeroKey = heroScopeKey
        let scopeMatches = loadedHeroScopeKey == currentHeroKey
        let cachedHeroEntry = scopeMatches ? nil : BrowseHeroSessionCache.entry(for: currentHeroKey)
        let visibleHeroCard = scopeMatches ? heroCard : cachedHeroEntry?.card
        let visibleLoadingHero = scopeMatches ? loadingHero : (visibleHeroCard == nil)
        let visibleHeroError = scopeMatches ? heroError : nil
        let visibleTint = scopeMatches ? activeTint : cachedHeroEntry?.tint
        let washReach = max(heroHeight + scrollTopInset + 96, (pageHeight * 0.78).rounded())

        ScrollView {
            LazyVStack(alignment: .leading, spacing: isRegular ? 24 : 20) {
                HStack {
                    Spacer()
                    PolarGlassChipGroup {
                        PolarGlassChip(active: true, glassID: ("section-category", sectionChipGlass), action: {
                            withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick) {
                                showingCategories = true
                            }
                        }) {
                            Text(PolarCatalogL10n.genreLabel(selectedGenre))
                                .lineLimit(1)
                                .contentTransition(.interpolate)
                            Image(systemName: "chevron.down")
                                .font(.polar(11, weight: .bold, relativeTo: .caption2))
                        }
                        .accessibilityLabel(
                            PolarL10n.format(
                                "apple_browse.a11yCategorySelected",
                                defaultValue: "Category: %1$@",
                                PolarCatalogL10n.genreLabel(selectedGenre)
                            )
                        )
                        .accessibilityHint(
                            PolarL10n.string("apple_browse.a11yChooseAnotherCategoryHint", defaultValue: "Choose another category")
                        )
                    }
                    Spacer()
                }
                .padding(.top, 4)

                ZStack {
                    if let card = visibleHeroCard {
                        DiscoverHeroStage(
                            card: card,
                            model: model,
                            genreTag: selectedGenre,
                            isResumable: model.continueWatchingMetaIDs.contains(card.id),
                            isQuickPlaying: quickPlayingId == card.id,
                            isBillboard: usesBillboardHero,
                            isRegular: isRegular,
                            heroWidth: max(280, pageWidth - heroHorizontalInset * 2),
                            heroHeight: heroHeight,
                            prefetchedMeta: scopeMatches ? prefetchedHeroMeta[card.id] : cachedHeroEntry?.meta,
                            prefetchedRatings: scopeMatches ? prefetchedHeroRatings[card.id] : cachedHeroEntry?.ratings,
                            refreshNonce: refreshNonce,
                            onQuickPlay: {
                                Task { await quickPlay(card) }
                            }
                        )
                        .id("\(card.id)|\(usesBillboardHero)")
                        .padding(.horizontal, heroHorizontalInset)
                        .transition(.opacity)
                    } else if visibleLoadingHero {
                        BrowseHeroSkeleton(isBillboard: usesBillboardHero, height: heroHeight)
                            .padding(.horizontal, heroHorizontalInset)
                            .transition(.opacity)
                    } else if let visibleHeroError {
                        PolarErrorState(
                            title: PolarL10n.format(
                                "apple_browse.loadGenreFailed",
                                defaultValue: "Couldn't Load %1$@",
                                PolarCatalogL10n.genreLabel(selectedGenre)
                            ),
                            message: visibleHeroError,
                            icon: "wifi.exclamationmark",
                            isRetrying: visibleLoadingHero,
                            onRetry: { Task { await loadHero() } }
                        )
                        .padding(.horizontal, heroHorizontalInset)
                        .transition(.opacity)
                    }
                }
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: visibleHeroCard?.id)
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: visibleLoadingHero)

                let excluded: Set<String> = visibleHeroCard.map { [$0.id] } ?? []
                ForEach(Array(shelves.enumerated()), id: \.element.key) { shelfIndex, shelf in
                    DiscoverShelfRow(
                        shelf: shelf,
                        model: model,
                        refreshNonce: refreshNonce,
                        showSeeAll: false,
                        excludeIds: excluded,
                        staggerOffset: 3 + shelfIndex * 6,
                        onQuickPlay: { card in
                            Task { await quickPlay(card) }
                        }
                    )
                }
            }
            .padding(.bottom, PolarSpacing.xl)
            .background(alignment: .top) {
                BrowseHeaderScrollOffsetProbe()
            }
        }
        .polarImmediateScrollTouches()
        .scrollContentBackground(.hidden)
        .background(alignment: .top) {
            ArtTintWashBackdrop(
                scrollChrome: scrollChrome,
                tint: visibleTint,
                reach: washReach,
                overscroll: 260
            )
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .modifier(BrowseHeaderScrollTracker(
            scrollChrome: scrollChrome,
            isCollapsed: $isHeaderCollapsed,
            contentTopInset: $scrollTopInset,
            headerExpandedHeight: 0,
            disableCollapse: true,
            onScrollYChange: { scrollY in
                let clampedWash = max(-260, min(washReach + 64, scrollY))
                if abs(clampedWash - scrollChrome.washScrollY) > 0.5 {
                    scrollChrome.washScrollY = clampedWash
                }
            }
        ))
        .navigationTitle(
            contentType == "movie"
                ? L10n.Nav.movies
                : PolarL10n.string("apple_browse.shows", defaultValue: "Shows")
        )
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size in
            pageWidth = size.width
            pageHeight = size.height
        }
        .refreshable {
            refreshNonce += 1
            await loadHero(forceRefresh: true)
        }
        .onReceive(NotificationCenter.default.publisher(for: AppModel.didClearAllCachesNotification)) { _ in
            heroPrefetchTask?.cancel()
            prefetchedHeroMeta = [:]
            prefetchedHeroRatings = [:]
            refreshNonce += 1
            Task { await loadHero(forceRefresh: true) }
        }
        .task(id: "\(model.client != nil)|\(contentType)|\(model.indexSource)|\(model.settings.language)|\(model.accountStatus.activeProfileId ?? "")|\(model.addonsRevision)") {
            await refreshCachedGenres()
        }
        .task(id: "\(model.client != nil)|\(heroScopeKey)") {
            await loadHero()
        }
        .task(id: "\(visibleHeroCard?.id ?? "")|\(heroScopeKey)|\(refreshNonce)") {
            guard let cardId = visibleHeroCard?.id, let url = visibleHeroCard?.background ?? visibleHeroCard?.poster else {
                activeTint = nil
                return
            }
            if let extracted = await ArtTintExtractor.shared.tint(for: url) {
                guard !Task.isCancelled, heroCard?.id == cardId, loadedHeroScopeKey == heroScopeKey else { return }
                let cacheKey = heroScopeKey
                BrowseHeroSessionCache.updateTint(extracted, for: cacheKey)
                if activeTint != extracted {
                    withAnimation(reduceMotion ? PolarMotion.reduced : .easeInOut(duration: 0.9)) {
                        activeTint = extracted
                    }
                }
            }
        }
        .fullScreenCover(isPresented: $showingCategories) {
            CategoriesGlassOverlay(
                title: contentType == "movie"
                    ? PolarL10n.string("apple_browse.movieCategories", defaultValue: "Movie Categories")
                    : PolarL10n.string("apple_browse.showCategories", defaultValue: "Show Categories"),
                genres: availableGenres,
                selected: selectedGenre,
                onPick: { picked in
                    withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui) {
                        if let picked {
                            selectedGenre = picked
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

    private func quickPlay(_ card: Card) async {
        guard quickPlayingId == nil else { return }
        quickPlayingId = card.id
        defer { quickPlayingId = nil }
        quickPlayRequest = await polarQuickPlayRequest(for: card, model: model)
    }

    private func loadHero(forceRefresh: Bool = false) async {
        let heroKey = heroScopeKey
        let scopeChanged = loadedHeroScopeKey != heroKey
        if scopeChanged {
            heroPrefetchTask?.cancel()
            heroCard = nil
            activeTint = nil
            prefetchedHeroMeta = [:]
            prefetchedHeroRatings = [:]
            heroError = nil
            loadingHero = true
            loadedHeroScopeKey = heroKey
        } else if forceRefresh {
            heroPrefetchTask?.cancel()
            prefetchedHeroMeta = [:]
            prefetchedHeroRatings = [:]
            BrowseHeroSessionCache.remove(for: heroKey)
        }

        if !forceRefresh, let cached = BrowseHeroSessionCache.entry(for: heroKey) {
            if heroCard?.id != cached.card.id || loadingHero {
                withAnimation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion)) {
                    heroCard = cached.card
                    if let tint = cached.tint {
                        activeTint = tint
                    }
                    loadingHero = false
                    heroError = nil
                }
            }
            if let meta = cached.meta, prefetchedHeroMeta[cached.card.id] == nil {
                prefetchedHeroMeta[cached.card.id] = meta
            }
            if let ratings = cached.ratings, prefetchedHeroRatings[cached.card.id] == nil {
                prefetchedHeroRatings[cached.card.id] = ratings
            }
        }

        guard let client = model.client else { return }
        let viewing = ViewingLimit.active(for: model)
        if heroCard == nil {
            loadingHero = true
        }
        heroError = nil
        do {
            let fetched = try await client.catalog(kind: contentType, id: "popular", skip: 0, genre: selectedGenre)
            let withArt = fetched.filter { $0.background != nil || $0.poster != nil }
            let allowed = await ViewingLimitCertificationResolver.shared.filterCards(withArt, limit: viewing, client: client)
            guard !Task.isCancelled else { return }
            let nextHero = allowed.first
            if let nextHero {
                if forceRefresh {
                    BrowseHeroSessionCache.store(
                        BrowseHeroSessionCache.Entry(card: nextHero, tint: nil, meta: nil, ratings: nil),
                        for: heroKey
                    )
                } else {
                    let existing = BrowseHeroSessionCache.entry(for: heroKey)
                    let preservedTint = existing?.card.id == nextHero.id ? existing?.tint : nil
                    let preservedMeta = prefetchedHeroMeta[nextHero.id] ?? (existing?.card.id == nextHero.id ? existing?.meta : nil)
                    let preservedRatings = prefetchedHeroRatings[nextHero.id] ?? (existing?.card.id == nextHero.id ? existing?.ratings : nil)
                    BrowseHeroSessionCache.store(
                        BrowseHeroSessionCache.Entry(card: nextHero, tint: preservedTint, meta: preservedMeta, ratings: preservedRatings),
                        for: heroKey
                    )
                }
            } else {
                BrowseHeroSessionCache.remove(for: heroKey)
            }
            withAnimation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion)) {
                heroCard = nextHero
                if nextHero == nil {
                    activeTint = nil
                }
                loadingHero = false
            }
            if let nextHero {
                prefetchHeroResources(for: nextHero, cacheKey: heroKey)
            }
        } catch {
            if !Task.isCancelled {
                withAnimation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion)) {
                    if heroCard == nil {
                        heroError = error.localizedDescription
                    }
                    loadingHero = false
                }
            }
        }
    }

    private func prefetchHeroResources(for card: Card, cacheKey: String) {
        let artPixelSize = usesBillboardHero ? 1600 : 1200
        let artURL = card.background ?? card.poster
        let logoURL = (card.logo?.isEmpty == false) ? card.logo : nil
        let isBillboard = usesBillboardHero
        let needsLogo = (card.logo ?? "").isEmpty
        let fetchRatings = model.settings.ratingsEnabled && model.settings.ratingsOnHero && card.id.hasPrefix("tt")
        let client = model.client

        heroPrefetchTask?.cancel()
        heroPrefetchTask = Task(priority: .utility) {
            if let artURL {
                await ImagePipeline.shared.prefetch(urls: [artURL], maxPixelSize: artPixelSize)
            }
            if let logoURL {
                await ImagePipeline.shared.prefetch(urls: [logoURL], maxPixelSize: 640)
            }
            guard let client, !Task.isCancelled else { return }
            let needsMetaFetch = (isBillboard || needsLogo) && prefetchedHeroMeta[card.id] == nil
            let needsRatingsFetch = fetchRatings && prefetchedHeroRatings[card.id] == nil
            async let metaTask: Title? = needsMetaFetch
                ? (try? await client.meta(kind: card.kind, id: card.id))
                : nil
            async let ratingsTask: TitleRatings? = needsRatingsFetch
                ? await client.ratings(imdbId: card.id, kind: card.kind)
                : nil
            let (meta, ratings) = await (metaTask, ratingsTask)
            guard !Task.isCancelled else { return }
            if let meta {
                prefetchedHeroMeta[card.id] = meta
                if let fetchedLogo = meta.card.logo, !fetchedLogo.isEmpty {
                    await ImagePipeline.shared.prefetch(urls: [fetchedLogo], maxPixelSize: 640)
                }
            }
            if let ratings {
                prefetchedHeroRatings[card.id] = ratings
            }
            if meta != nil || ratings != nil {
                BrowseHeroSessionCache.updateMeta(meta, ratings: ratings, for: cacheKey)
            }
        }
    }
}

// MARK: - Clean Poster Grid (for filtered Discover, Add-on catalogs & See All)

struct CatalogGridContent: View {
    let contentType: String
    let catalogId: String
    let genre: String?
    let seedId: String?
    var addonCatalog: AddonCatalogInfo? = nil
    var era: DiscoverEra = .any
    var minRating: DiscoverMinRating = .any
    @Bindable var model: AppModel
    var topContentMargin: CGFloat = 0
    var topIndicatorMargin: CGFloat = 0
    var includeHeaderScrollProbe: Bool = false
    var onQuickPlay: ((Card) -> Void)? = nil
    var onResetFilters: (() -> Void)? = nil

    @State private var rawItems: [Card] = []
    @State private var cachedFilteredItems: [Card] = []
    @State private var seenFetchedIds: Set<String> = []
    @State private var rawFetchedCount = 0
    @State private var loadedScopeKey = ""
    @State private var loading = true
    @State private var loadingMore = false
    @State private var hasMore = true
    @State private var needsManualLoadMore = false
    @State private var errorMessage: String?
    @State private var loadMoreError: String?
    @State private var requestToken = 0
    @State private var fallbackQuickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingId: String?

    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarToast) private var polarToast

    private var isRegular: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var gutter: CGFloat {
        isRegular ? 26 : 12
    }

    private var gridSpacing: CGFloat {
        isRegular ? 16 : 10
    }

    private var columns: [GridItem] {
        let minWidth: CGFloat = isRegular
            ? max(140, cardStyle.posterWidth)
            : max(104, cardStyle.posterWidth - 6)
        return [GridItem(.adaptive(minimum: minWidth, maximum: minWidth * 1.45), spacing: gridSpacing)]
    }

    private var queryKey: String {
        let addonKey = addonCatalog.map { "\($0.manifestUrl):\($0.catalogId)" } ?? ""
        return "\(model.client != nil)|\(contentType)|\(catalogId)|\(addonKey)|\(genre ?? "")|\(seedId ?? "")|\(BrowseSessionScope.browseScopeKey(model: model))"
    }

    private var hasClientRefinements: Bool {
        era != .any || minRating != .any
    }

    private func rebuildFilteredItems() {
        guard hasClientRefinements else {
            cachedFilteredItems = rawItems
            return
        }
        cachedFilteredItems = rawItems.filter { era.matches(card: $0) && minRating.matches(card: $0) }
    }

    var body: some View {
        let scopeMatches = loadedScopeKey == queryKey
        let activeRawItems = scopeMatches ? rawItems : []
        let displayedItems = scopeMatches ? cachedFilteredItems : []
        let activeLoading = scopeMatches ? loading : true
        let activeError = scopeMatches ? errorMessage : nil

        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 0) {
                    Color.clear
                        .frame(height: 0)
                        .id("discover.top")

                    ZStack(alignment: .top) {
                        if activeLoading && activeRawItems.isEmpty {
                            LazyVGrid(columns: columns, spacing: isRegular ? 18 : 12) {
                                ForEach(0..<12, id: \.self) { idx in
                                    BrowsePosterCardSkeleton(
                                        cardStyle: cardStyle,
                                        width: nil,
                                        staggerIndex: idx
                                    )
                                }
                            }
                            .padding(.horizontal, gutter)
                            .padding(.vertical, PolarSpacing.md)
                            .transition(.opacity)
                        } else if let activeError, activeRawItems.isEmpty {
                            PolarErrorState(
                                title: PolarL10n.string("apple_browse.loadCatalogFailed", defaultValue: "Couldn't Load Catalog"),
                                message: activeError,
                                icon: "wifi.exclamationmark",
                                isRetrying: activeLoading,
                                onRetry: {
                                    Task { await loadInitial() }
                                }
                            )
                            .padding(.top, 36)
                            .transition(.opacity)
                        } else if displayedItems.isEmpty {
                            PolarEmptyState(
                                icon: hasClientRefinements ? "line.3.horizontal.decrease.circle" : "film.stack",
                                title: hasClientRefinements
                                    ? PolarL10n.string("apple_browse.noMatchingTitles", defaultValue: "No Matching Titles")
                                    : PolarL10n.string("apple_browse.noTitlesFound", defaultValue: "No Titles Found"),
                                message: hasClientRefinements
                                    ? PolarL10n.string("apple_browse.noMatchingTitlesMessage", defaultValue: "Try widening the era or minimum rating filter.")
                                    : PolarL10n.string("apple_browse.noTitlesFoundMessage", defaultValue: "Try a different genre or catalog."),
                                actionTitle: (onResetFilters != nil && (hasClientRefinements || genre != nil || addonCatalog != nil))
                                    ? PolarL10n.string("apple_browse.resetFilters", defaultValue: "Reset Filters")
                                    : nil,
                                actionIcon: "arrow.counterclockwise",
                                action: (onResetFilters != nil && (hasClientRefinements || genre != nil || addonCatalog != nil)) ? onResetFilters : nil,
                                secondaryTitle: (hasClientRefinements && hasMore && seedId == nil)
                                    ? PolarL10n.string("apple_browse.loadMoreResults", defaultValue: "Load More Results")
                                    : nil,
                                secondaryAction: (hasClientRefinements && hasMore && seedId == nil) ? { Task { await loadMore() } } : nil
                            )
                            .padding(.top, 36)
                            .transition(.opacity)
                        } else {
                            VStack(alignment: .leading, spacing: PolarSpacing.md) {
                                LazyVGrid(columns: columns, spacing: isRegular ? 18 : 12) {
                                    ForEach(Array(displayedItems.enumerated()), id: \.element.id) { index, card in
                                        TitleDrawerButton(
                                            card: card,
                                            imageURL: card.poster ?? card.background,
                                            cornerRadius: PolarRadii.poster
                                        ) {
                                            SavedStatePosterCard(card: card, model: model)
                                        }
                                        .contextMenu {
                                            CardContextMenu(
                                                card: card,
                                                model: model,
                                                onQuickPlay: {
                                                    triggerQuickPlay(card)
                                                }
                                            )
                                        }
                                        .onAppear {
                                            if index >= max(0, displayedItems.count - 6),
                                               hasMore,
                                               !loading,
                                               !loadingMore,
                                               !needsManualLoadMore,
                                               seedId == nil {
                                                Task { await loadMore() }
                                            }
                                        }
                                    }
                                    if loadingMore {
                                        ForEach(0..<3, id: \.self) { idx in
                                            BrowsePosterCardSkeleton(
                                                cardStyle: cardStyle,
                                                width: nil,
                                                staggerIndex: idx
                                            )
                                            .transition(.opacity)
                                        }
                                    }
                                }
                                .padding(.horizontal, gutter)
                                .padding(.vertical, PolarSpacing.md)

                                if let loadMoreError, !loadingMore {
                                    VStack(spacing: 8) {
                                        Text(
                                            PolarL10n.format(
                                                "apple_browse.loadMoreFailed",
                                                defaultValue: "Couldn't load more titles (%1$@)",
                                                CoreDiagnostics.redact(loadMoreError)
                                            )
                                        )
                                            .polarText(.caption)
                                            .foregroundStyle(PolarColors.inkSecondary)
                                            .multilineTextAlignment(.center)
                                        Button(PolarL10n.string("apple_browse.tryAgain", defaultValue: "Try Again")) {
                                            Task { await loadMore() }
                                        }
                                        .buttonStyle(PolarGlassButtonStyle())
                                    }
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, PolarSpacing.md)
                                    .padding(.horizontal, gutter)
                                } else if needsManualLoadMore, hasMore, !loadingMore, seedId == nil {
                                    Button(PolarL10n.string("apple_browse.loadMoreResults", defaultValue: "Load More Results")) {
                                        Task { await loadMore() }
                                    }
                                    .buttonStyle(PolarGlassButtonStyle())
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, PolarSpacing.md)
                                    .padding(.horizontal, gutter)
                                }
                            }
                            .opacity(activeLoading ? 0.55 : 1.0)
                            .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: activeLoading)
                            .transition(.opacity)
                        }
                    }
                    .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: activeLoading && activeRawItems.isEmpty)
                }
                .background(alignment: .top) {
                    if includeHeaderScrollProbe {
                        BrowseHeaderScrollOffsetProbe()
                    }
                }
            }
            .polarImmediateScrollTouches()
            .contentMargins(.top, topContentMargin, for: .scrollContent)
            .contentMargins(.top, topIndicatorMargin, for: .scrollIndicators)
            .scrollContentBackground(.hidden)
            .refreshable {
                await loadInitial()
            }
            .task(id: queryKey) {
                proxy.scrollTo("discover.top", anchor: .top)
                await loadInitial()
            }
            .onChange(of: era) { _, _ in
                rebuildFilteredItems()
            }
            .onChange(of: minRating) { _, _ in
                rebuildFilteredItems()
            }
            .task(id: "\(era.rawValue)|\(minRating.rawValue)") {
                rebuildFilteredItems()
                if hasClientRefinements && cachedFilteredItems.count < 12 && hasMore && !loading && seedId == nil {
                    var attempts = 0
                    while cachedFilteredItems.count < 12 && hasMore && attempts < 2 && !Task.isCancelled {
                        attempts += 1
                        await loadMore()
                    }
                }
            }
        }
        .fullScreenCover(item: $fallbackQuickPlayRequest, onDismiss: {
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

    private func triggerQuickPlay(_ card: Card) {
        if let onQuickPlay {
            onQuickPlay(card)
            return
        }
        Task {
            guard quickPlayingId == nil else { return }
            quickPlayingId = card.id
            defer { quickPlayingId = nil }
            fallbackQuickPlayRequest = await polarQuickPlayRequest(for: card, model: model)
        }
    }

    private func loadInitial() async {
        let scope = queryKey
        if loadedScopeKey != scope {
            rawItems = []
            cachedFilteredItems = []
            seenFetchedIds = []
            rawFetchedCount = 0
            errorMessage = nil
            loadMoreError = nil
            needsManualLoadMore = false
            loading = true
            loadedScopeKey = scope
        }
        guard let client = model.client else { return }
        requestToken += 1
        let token = requestToken
        loading = true
        loadingMore = false
        errorMessage = nil
        loadMoreError = nil
        needsManualLoadMore = false
        let canPage = seedId == nil && (addonCatalog?.supportsSkip ?? true)
        hasMore = canPage
        defer {
            if token == requestToken {
                loading = false
            }
        }
        do {
            let viewing = ViewingLimit.active(for: model)
            var nextSeen = Set<String>()
            var totalFetched = 0
            var collectedAllowed: [Card] = []
            var reachedEnd = !canPage
            let maxInitialPages = canPage ? 3 : 1
            var pagesFetched = 0

            while pagesFetched < maxInitialPages {
                let skip = UInt32(totalFetched)
                let fetched: [Card]
                if let seedId {
                    fetched = try await client.recommend(kind: contentType, id: seedId)
                } else if let addon = addonCatalog {
                    fetched = try await client.addonCatalog(
                        manifestUrl: addon.manifestUrl,
                        kind: addon.kind,
                        catalogId: addon.catalogId,
                        skip: skip,
                        genre: genre
                    )
                } else {
                    fetched = try await client.catalog(kind: contentType, id: catalogId, skip: skip, genre: genre)
                }
                guard token == requestToken, !Task.isCancelled else { return }
                totalFetched += fetched.count
                let deduped = Self.filterUnseenWithArtwork(incoming: fetched, seenIds: &nextSeen)
                let allowed = await ViewingLimitCertificationResolver.shared.filterCards(deduped, limit: viewing, client: client)
                guard token == requestToken, !Task.isCancelled else { return }
                pagesFetched += 1

                if !allowed.isEmpty {
                    collectedAllowed.append(contentsOf: allowed)
                }
                if !canPage || fetched.count < 15 || deduped.isEmpty {
                    reachedEnd = true
                    break
                }
                if !collectedAllowed.isEmpty {
                    break
                }
            }

            seenFetchedIds = nextSeen
            rawFetchedCount = totalFetched
            rawItems = collectedAllowed
            rebuildFilteredItems()
            hasMore = canPage && !reachedEnd
            let prefetchURLs = cachedFilteredItems.prefix(12).compactMap { $0.poster ?? $0.background }
            if !prefetchURLs.isEmpty {
                await ImagePipeline.shared.prefetch(urls: prefetchURLs, maxPixelSize: 640)
            }
        } catch {
            guard token == requestToken, !Task.isCancelled else { return }
            errorMessage = error.localizedDescription
            rawItems = []
            cachedFilteredItems = []
            seenFetchedIds = []
            rawFetchedCount = 0
        }
    }

    private func loadMore() async {
        guard let client = model.client, !loading, !loadingMore, hasMore else { return }
        let token = requestToken
        loadingMore = true
        loadMoreError = nil
        needsManualLoadMore = false
        defer {
            if token == requestToken {
                loadingMore = false
            }
        }
        let viewing = ViewingLimit.active(for: model)
        let maxBackfillPages = 3
        var pagesFetched = 0
        var collectedAllowed: [Card] = []
        var reachedEnd = false

        do {
            while pagesFetched < maxBackfillPages {
                let skip = UInt32(max(rawFetchedCount, rawItems.count))
                let page: [Card]
                if let addon = addonCatalog {
                    page = try await client.addonCatalog(
                        manifestUrl: addon.manifestUrl,
                        kind: addon.kind,
                        catalogId: addon.catalogId,
                        skip: skip,
                        genre: genre
                    )
                } else {
                    page = try await client.catalog(kind: contentType, id: catalogId, skip: skip, genre: genre)
                }
                guard token == requestToken, !Task.isCancelled else { return }
                rawFetchedCount += page.count
                let added = Self.filterUnseenWithArtwork(incoming: page, seenIds: &seenFetchedIds)
                let allowed = await ViewingLimitCertificationResolver.shared.filterCards(added, limit: viewing, client: client)
                guard token == requestToken, !Task.isCancelled else { return }
                pagesFetched += 1

                if page.isEmpty || added.isEmpty {
                    reachedEnd = true
                    break
                }
                if !allowed.isEmpty {
                    collectedAllowed.append(contentsOf: allowed)
                    break
                }
            }

            if reachedEnd {
                hasMore = false
            }
            if !collectedAllowed.isEmpty {
                rawItems.append(contentsOf: collectedAllowed)
                rebuildFilteredItems()
                let prefetchURLs = collectedAllowed.prefix(12).compactMap { $0.poster ?? $0.background }
                if !prefetchURLs.isEmpty {
                    await ImagePipeline.shared.prefetch(urls: prefetchURLs, maxPixelSize: 640)
                }
            } else if !reachedEnd {
                // Bounded 3-page backfill returned 0 allowed items under Viewing Limit;
                // expose a manual Load More control so pagination never stalls permanently.
                needsManualLoadMore = true
            }
        } catch {
            guard token == requestToken, !Task.isCancelled else { return }
            loadMoreError = error.localizedDescription
        }
    }

    static func filterUnseenWithArtwork(incoming: [Card], seenIds: inout Set<String>) -> [Card] {
        var added: [Card] = []
        for card in incoming where (card.poster != nil || card.background != nil) && seenIds.insert(card.id).inserted {
            added.append(card)
        }
        return added
    }

    static func appendUniqueWithArtwork(existing: [Card], incoming: [Card]) -> [Card] {
        var seen = Set(existing.map(\.id))
        return existing + filterUnseenWithArtwork(incoming: incoming, seenIds: &seen)
    }
}
