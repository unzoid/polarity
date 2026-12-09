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

    static func releaseYear(from releaseInfo: String?) -> Int? {
        guard let text = releaseInfo else { return nil }
        guard let range = text.range(of: #"(19|20)\d{2}"#, options: .regularExpression) else { return nil }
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
    @State private var activeTint: ArtTint?
    @State private var refreshNonce = 0
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingId: String?
    @State private var pageWidth: CGFloat = 393
    @State private var pageHeight: CGFloat = 852
    @State private var topInset: CGFloat = 170
    @State private var washScrollY: CGFloat = 0
    @State private var headerFill: Double = 0
    @State private var isHeaderCollapsed = false
    @Namespace private var chipGlass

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
        model.client?.discoverCatalogs(kind: contentType) ?? []
    }

    private var addonCatalogsForType: [AddonCatalogInfo] {
        model.addonCatalogs.filter { $0.kind == contentType }
    }

    private var genres: [String] {
        if let addon = selectedAddonCatalog {
            return addon.genres
        }
        return model.client?.browseGenres(kind: contentType) ?? [
            "Action", "Adventure", "Animation", "Comedy", "Crime",
            "Documentary", "Drama", "Fantasy", "Horror", "Mystery",
            "Romance", "Sci-Fi", "Thriller",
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
                    backdropFill: hasNonDefaultRefinement ? max(headerFill, 0.92) : headerFill,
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
                    DiscoverProfileAvatarMenu(model: model)
                }
            }
        }
        .onChange(of: hasNonDefaultRefinement) { _, filtered in
            if filtered {
                isHeaderCollapsed = false
                headerFill = 0.92
            } else {
                isHeaderCollapsed = false
                headerFill = 0
            }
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
                backdropFill: $headerFill,
                isCollapsed: $isHeaderCollapsed,
                contentTopInset: $topInset,
                headerExpandedHeight: browseHeaderHeight,
                disableCollapse: isRegular || isPhoneLandscape
            ))
            .modifier(DiscoverSoftScrollEdgeModifier())
        }
    }

    private var editorialScrollView: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: isRegular ? 24 : 20) {
                if isRegular {
                    topChipsRow
                        .padding(.top, PolarSpacing.xs)
                }

                if let card = heroCard {
                    DiscoverHeroStage(
                        card: card,
                        model: model,
                        genreTag: selectedGenre,
                        isResumable: model.continueWatching.contains { $0.metaId == card.id },
                        isQuickPlaying: quickPlayingId == card.id,
                        isBillboard: usesBillboardHero,
                        isRegular: isRegular,
                        heroWidth: max(280, pageWidth - heroHorizontalInset * 2),
                        heroHeight: heroHeight,
                        onQuickPlay: {
                            Task { await quickPlay(card) }
                        }
                    )
                    .id("\(card.id)|\(usesBillboardHero)")
                    .padding(.horizontal, heroHorizontalInset)
                } else if loadingHero {
                    PolarSkeleton(cornerRadius: usesBillboardHero ? PolarRadii.billboard : PolarRadii.heroCard)
                        .frame(height: heroHeight)
                        .padding(.horizontal, heroHorizontalInset)
                } else if let heroError {
                    PolarErrorState(
                        title: PolarL10n.string("apple_browse.loadDiscoverFailed", defaultValue: "Couldn't Load Discover"),
                        message: heroError,
                        icon: "wifi.exclamationmark",
                        isRetrying: loadingHero,
                        onRetry: { Task { await loadEditorialHero() } }
                    )
                    .padding(.horizontal, heroHorizontalInset)
                }

                let excluded: Set<String> = heroCard.map { [$0.id] } ?? []
                ForEach(editorialShelves, id: \.key) { shelf in
                    DiscoverShelfRow(
                        shelf: shelf,
                        model: model,
                        refreshNonce: refreshNonce,
                        showSeeAll: true,
                        excludeIds: excluded,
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
        .contentMargins(.top, browseHeaderHeight, for: .scrollContent)
        .contentMargins(.top, browseHeaderIndicatorInset, for: .scrollIndicators)
        .scrollContentBackground(.hidden)
        .background(alignment: .top) {
            ArtTintWashView(
                tint: activeTint,
                reach: max(heroHeight + 260, (pageHeight * 0.78).rounded()),
                overscroll: 260
            )
            .offset(y: -260 - washScrollY)
            .ignoresSafeArea(edges: [.top, .horizontal])
        }
        .modifier(BrowseHeaderScrollTracker(
            backdropFill: $headerFill,
            isCollapsed: $isHeaderCollapsed,
            contentTopInset: $topInset,
            headerExpandedHeight: browseHeaderHeight,
            disableCollapse: isRegular || isPhoneLandscape,
            onScrollYChange: { scrollY in
                let maxReach = max(heroHeight + 260, (pageHeight * 0.78).rounded()) + 64
                let clampedWash = max(-260, min(maxReach, scrollY))
                if abs(clampedWash - washScrollY) > 0.5 {
                    washScrollY = clampedWash
                }
            }
        ))
        .modifier(DiscoverSoftScrollEdgeModifier())
        .refreshable {
            refreshNonce += 1
            await loadEditorialHero()
        }
        .task(id: "\(contentType)|\(selectedGenre ?? "")|\(model.indexSource)|\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)") {
            await loadEditorialHero()
        }
        .task(id: heroCard?.id) {
            guard let cardId = heroCard?.id, let url = heroCard?.background ?? heroCard?.poster else {
                activeTint = nil
                return
            }
            if let extracted = await ArtTintExtractor.shared.tint(for: url) {
                guard !Task.isCancelled, heroCard?.id == cardId else { return }
                withAnimation(reduceMotion ? PolarMotion.reduced : .easeInOut(duration: 0.9)) {
                    activeTint = extracted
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

    private func loadEditorialHero() async {
        guard let client = model.client else { return }
        let viewing = ViewingLimit.active(for: model)
        loadingHero = heroCard == nil
        heroError = nil
        do {
            let cat = selectedGenre != nil ? "popular" : "trending"
            let fetched = try await client.catalog(kind: contentType, id: cat, skip: 0, genre: selectedGenre)
            let withArt = fetched.filter { $0.background != nil || $0.poster != nil }
            let allowed = await ViewingLimitCertificationResolver.shared.filterCards(withArt, limit: viewing, client: client)
            guard !Task.isCancelled else { return }
            heroCard = allowed.first
        } catch {
            if !Task.isCancelled {
                heroCard = nil
                heroError = error.localizedDescription
            }
        }
        loadingHero = false
    }
}

// MARK: - Profile Avatar Menu

/// 28pt r6 profile avatar glyph inside a 44×44pt bare hit target, opening Profiles & Settings
/// (matching desktop `ProfileButton` and #28 #2 / #94 P1 #4).
private struct DiscoverProfileAvatarMenu: View {
    @Bindable var model: AppModel

    var body: some View {
        Button {
            PolarHaptics.selection()
            model.showingProfileSwitcher = true
        } label: {
            ProfileAvatarView(
                avatarID: model.activeProfile?.avatar,
                name: model.activeProfile?.name ?? L10n.Account.guestMode,
                size: 28,
                showBorder: false,
                cornerRadius: 6
            )
            .frame(width: 44, height: 44)
            .contentShape(Rectangle())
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
    let onQuickPlay: () -> Void

    @Environment(\.titleDrawer) private var drawer
    @State private var hapticCount = 0
    @State private var box = ScreenFrameBox()
    @State private var heroRatings: TitleRatings?
    @State private var heroRatingsCardId: String?
    @State private var billboardMeta: Title?
    @State private var billboardMetaCardId: String?

    private var cornerRadius: CGFloat {
        isBillboard ? PolarRadii.billboard : PolarRadii.heroCard
    }

    private var resolvedArtURL: String? {
        if isBillboard {
            return billboardMeta?.card.background ?? card.background ?? card.poster
        }
        return card.background ?? card.poster
    }

    private var resolvedLogoURL: String? {
        let metaLogo = billboardMetaCardId == card.id ? billboardMeta?.card.logo : nil
        if let logo = card.logo, !logo.isEmpty { return logo }
        if let metaLogo, !metaLogo.isEmpty { return metaLogo }
        return nil
    }

    private var billboardDescription: String? {
        guard billboardMetaCardId == card.id,
              let raw = billboardMeta?.description?.trimmingCharacters(in: .whitespacesAndNewlines),
              !raw.isEmpty else { return nil }
        return raw
    }

    private var resolvedGenres: [String] {
        if let genreTag, !genreTag.isEmpty { return [genreTag] }
        guard billboardMetaCardId == card.id else { return [] }
        return Array((billboardMeta?.genres ?? []).prefix(2))
    }

    var body: some View {
        let saved = model.isSaved(card.id)
        let artURL = resolvedArtURL
        let playTitle = isResumable ? L10n.Detail.resume : L10n.Detail.play
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)

        Group {
            if isBillboard {
                billboardHero(artURL: artURL, playTitle: playTitle, saved: saved)
            } else {
                portraitHero(artURL: artURL, playTitle: playTitle, saved: saved)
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
        .shadow(color: PolarColors.onArtworkCanvas.opacity(0.40), radius: 15, y: 10)
        .trackScreenFrame(box)
        .contentShape(shape)
        #if os(iOS)
        .hoverEffect(.highlight)
        #endif
        .onTapGesture {
            openDrawer(artURL: artURL)
        }
        .contextMenu {
            CardContextMenu(card: card, model: model, onQuickPlay: onQuickPlay)
        }
        .accessibilityElement(children: .contain)
        .accessibilityAction(named: PolarL10n.string("apple_browse.openDetails", defaultValue: "Open Details")) {
            openDrawer(artURL: artURL)
        }
        .opacity(box.hidden ? 0 : 1)
        .sensoryFeedback(.impact(flexibility: .soft), trigger: hapticCount)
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
        .task(id: "\(card.id)|\(isBillboard)") {
            let needsLogo = (card.logo ?? "").isEmpty
            guard (isBillboard || needsLogo), billboardMetaCardId != card.id, let client = model.client else { return }
            let targetId = card.id
            if let meta = try? await client.meta(kind: card.kind, id: targetId),
               !Task.isCancelled,
               card.id == targetId {
                billboardMeta = meta
                billboardMetaCardId = targetId
            }
        }
    }

    private func portraitHero(artURL: String?, playTitle: String, saved: Bool) -> some View {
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
                .frame(maxWidth: max(220, heroWidth * 0.84), alignment: .center)

                heroMetadataLine(genres: genreTag.map { [$0] } ?? [])

                if model.settings.ratingsEnabled,
                   model.settings.ratingsOnHero,
                   heroRatingsCardId == card.id,
                   let heroRatings {
                    RatingPillsRow(ratings: heroRatings, settings: model.settings, onArtwork: true)
                        .frame(maxWidth: .infinity)
                }

                HStack(spacing: 8) {
                    playButton(playTitle: playTitle)
                    myListButton(saved: saved)
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 16)
            .environment(\.colorScheme, .dark)
        }
        .environment(\.colorScheme, .dark)
    }

    private func billboardHero(artURL: String?, playTitle: String, saved: Bool) -> some View {
        let compact = !isRegular
        let inset: CGFloat = isRegular ? 24 : (heroHeight < 230 ? 12 : 16)
        let availableWidth = max(260, heroWidth - inset * 2)
        let copyMaxWidth = min(availableWidth, max(280, heroWidth * 0.56))
        let logoMaxWidth = min(452, copyMaxWidth)
        let logoMaxHeight: CGFloat = isRegular ? 130 : 54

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
                .frame(maxWidth: logoMaxWidth, maxHeight: logoMaxHeight, alignment: .bottomLeading)

                heroMetadataLine(genres: resolvedGenres)
                    .frame(maxWidth: copyMaxWidth, alignment: .leading)

                if model.settings.ratingsEnabled,
                   model.settings.ratingsOnHero,
                   heroRatingsCardId == card.id,
                   let heroRatings {
                    RatingPillsRow(ratings: heroRatings, settings: model.settings, onArtwork: true)
                        .frame(maxWidth: copyMaxWidth, alignment: .leading)
                }

                if heroHeight >= 290, let description = billboardDescription {
                    Text(description)
                        .polarText(.body)
                        .foregroundStyle(PolarColors.onArtworkSecondary)
                        .lineLimit(3)
                        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                        .frame(maxWidth: copyMaxWidth, alignment: .leading)
                }

                HStack(spacing: 10) {
                    playButton(playTitle: playTitle)
                        .frame(maxWidth: 236)
                    myListButton(saved: saved)
                        .frame(maxWidth: 236)
                }
                .frame(maxWidth: min(availableWidth, 482), alignment: .leading)
                .padding(.top, 2)
            }
            .frame(maxWidth: min(availableWidth, max(copyMaxWidth, 482)), alignment: .leading)
            .padding(inset)
            .environment(\.colorScheme, .dark)
        }
        .environment(\.colorScheme, .dark)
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

    private func myListButton(saved: Bool) -> some View {
        PolarHeroGlassButton(prominent: false, height: 40, action: {
            hapticCount += 1
            model.toggleLibrary(card: card)
        }) {
            Image(systemName: saved ? "checkmark" : "plus")
                .font(.polar(16, weight: .semibold, relativeTo: .subheadline))
                .contentTransition(.symbolEffect(.replace))
            Text(PolarL10n.string("apple_browse.myList", defaultValue: "My List"))
                .lineLimit(1)
                .minimumScaleFactor(0.85)
        }
        .accessibilityLabel(
            saved
                ? PolarL10n.format("apple_browse.a11yRemoveFromMyList", defaultValue: "Remove %1$@ from My List", card.name)
                : PolarL10n.format("apple_browse.a11yAddToMyList", defaultValue: "Add %1$@ to My List", card.name)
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
    var onQuickPlay: ((Card) -> Void)? = nil

    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarL10n) private var polarL10n

    @State private var cards: [Card] = []
    @State private var loaded = false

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

    private var displayedCards: [Card] {
        guard !excludeIds.isEmpty else { return cards }
        let filtered = cards.filter { !excludeIds.contains($0.id) }
        return filtered.isEmpty ? cards : filtered
    }

    var body: some View {
        Group {
            if !loaded || !displayedCards.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    sectionHeader
                        .padding(.horizontal, gutter)

                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: cardSpacing) {
                            if !loaded {
                                ForEach(0..<5, id: \.self) { _ in
                                    PolarSkeleton(cornerRadius: PolarRadii.poster)
                                        .frame(width: posterWidth, height: (posterWidth * 1.5).rounded())
                                }
                            } else {
                                ForEach(displayedCards, id: \.id) { card in
                                    TitleDrawerButton(
                                        card: card,
                                        imageURL: card.poster ?? card.background,
                                        cornerRadius: PolarRadii.poster
                                    ) {
                                        PosterCard(
                                            card: card,
                                            isSaved: model.isSaved(card.id)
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
                        }
                        .padding(.horizontal, gutter)
                    }
                    .id(polarL10n.layoutDirection)
                }
            }
        }
        .task(id: "\(shelf.key)|\(refreshNonce)|\(model.indexSource)|\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)") {
            guard let client = model.client else { return }
            let viewing = ViewingLimit.active(for: model)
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
                let allowed = await ViewingLimitCertificationResolver.shared.filterCards(deduped, limit: viewing, client: client)
                guard !Task.isCancelled else { return }
                cards = allowed
            } catch {
                guard !Task.isCancelled else { return }
                cards = []
            }
            guard !Task.isCancelled else { return }
            withAnimation(reduceMotion ? nil : .smooth(duration: 0.3)) { loaded = true }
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

    @State private var selectedGenre: String
    @State private var showingCategories = false
    @State private var heroCard: Card?
    @State private var loadingHero = true
    @State private var heroError: String?
    @State private var activeTint: ArtTint?
    @State private var refreshNonce = 0
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingId: String?
    @State private var pageWidth: CGFloat = 393
    @State private var pageHeight: CGFloat = 852
    @State private var topInset: CGFloat = 100
    @Namespace private var sectionChipGlass

    init(initialGenre: String, contentType: String, model: AppModel) {
        self.initialGenre = initialGenre
        self.contentType = contentType
        self.model = model
        self._selectedGenre = State(initialValue: initialGenre)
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
        model.client?.browseGenres(kind: contentType) ?? [
            "Action", "Adventure", "Animation", "Comedy", "Crime",
            "Documentary", "Drama", "Fantasy", "Horror", "Mystery",
            "Romance", "Sci-Fi", "Thriller",
        ]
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

                if let card = heroCard {
                    DiscoverHeroStage(
                        card: card,
                        model: model,
                        genreTag: selectedGenre,
                        isResumable: model.continueWatching.contains { $0.metaId == card.id },
                        isQuickPlaying: quickPlayingId == card.id,
                        isBillboard: usesBillboardHero,
                        isRegular: isRegular,
                        heroWidth: max(280, pageWidth - heroHorizontalInset * 2),
                        heroHeight: heroHeight,
                        onQuickPlay: {
                            Task { await quickPlay(card) }
                        }
                    )
                    .id("\(card.id)|\(usesBillboardHero)")
                    .padding(.horizontal, heroHorizontalInset)
                } else if loadingHero {
                    PolarSkeleton(cornerRadius: usesBillboardHero ? PolarRadii.billboard : PolarRadii.heroCard)
                        .frame(height: heroHeight)
                        .padding(.horizontal, heroHorizontalInset)
                } else if let heroError {
                    PolarErrorState(
                        title: PolarL10n.format(
                            "apple_browse.loadGenreFailed",
                            defaultValue: "Couldn't Load %1$@",
                            PolarCatalogL10n.genreLabel(selectedGenre)
                        ),
                        message: heroError,
                        icon: "wifi.exclamationmark",
                        isRetrying: loadingHero,
                        onRetry: { Task { await loadHero() } }
                    )
                    .padding(.horizontal, heroHorizontalInset)
                }

                let excluded: Set<String> = heroCard.map { [$0.id] } ?? []
                ForEach(shelves, id: \.key) { shelf in
                    DiscoverShelfRow(
                        shelf: shelf,
                        model: model,
                        refreshNonce: refreshNonce,
                        showSeeAll: false,
                        excludeIds: excluded,
                        onQuickPlay: { card in
                            Task { await quickPlay(card) }
                        }
                    )
                }
            }
            .padding(.bottom, PolarSpacing.xl)
        }
        .scrollContentBackground(.hidden)
        .background(alignment: .top) {
            ArtTintWashView(
                tint: activeTint,
                reach: max(heroHeight + 260, (pageHeight * 0.78).rounded()),
                overscroll: 260
            )
            .offset(y: -260)
            .ignoresSafeArea(edges: [.top, .horizontal])
        }
        .background(PolarColors.canvas.ignoresSafeArea())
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
        .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.top } action: { topInset = $0 }
        .refreshable {
            refreshNonce += 1
            await loadHero()
        }
        .task(id: "\(selectedGenre)|\(contentType)|\(model.indexSource)|\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)") {
            await loadHero()
        }
        .task(id: heroCard?.id) {
            guard let cardId = heroCard?.id, let url = heroCard?.background ?? heroCard?.poster else {
                activeTint = nil
                return
            }
            if let extracted = await ArtTintExtractor.shared.tint(for: url) {
                guard !Task.isCancelled, heroCard?.id == cardId else { return }
                withAnimation(reduceMotion ? PolarMotion.reduced : .easeInOut(duration: 0.9)) {
                    activeTint = extracted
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
        }
    }

    private func quickPlay(_ card: Card) async {
        guard quickPlayingId == nil else { return }
        quickPlayingId = card.id
        defer { quickPlayingId = nil }
        quickPlayRequest = await polarQuickPlayRequest(for: card, model: model)
    }

    private func loadHero() async {
        guard let client = model.client else { return }
        let viewing = ViewingLimit.active(for: model)
        loadingHero = heroCard == nil
        heroError = nil
        do {
            let fetched = try await client.catalog(kind: contentType, id: "popular", skip: 0, genre: selectedGenre)
            let withArt = fetched.filter { $0.background != nil || $0.poster != nil }
            let allowed = await ViewingLimitCertificationResolver.shared.filterCards(withArt, limit: viewing, client: client)
            guard !Task.isCancelled else { return }
            heroCard = allowed.first
        } catch {
            if !Task.isCancelled {
                heroCard = nil
                heroError = error.localizedDescription
            }
        }
        loadingHero = false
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
    @State private var seenFetchedIds: Set<String> = []
    @State private var rawFetchedCount = 0
    @State private var loading = true
    @State private var loadingMore = false
    @State private var hasMore = true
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
        let profileId = model.accountStatus.activeProfileId ?? ""
        let viewingKey = ViewingLimit.active(for: model).cacheKey
        return "\(contentType)|\(catalogId)|\(addonKey)|\(genre ?? "")|\(seedId ?? "")|\(model.indexSource)|\(profileId)|\(viewingKey)"
    }

    private var hasClientRefinements: Bool {
        era != .any || minRating != .any
    }

    private var filteredItems: [Card] {
        guard hasClientRefinements else { return rawItems }
        return rawItems.filter { era.matches(card: $0) && minRating.matches(card: $0) }
    }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 0) {
                    Color.clear
                        .frame(height: 0)
                        .id("discover.top")

                    if loading && rawItems.isEmpty {
                    LazyVGrid(columns: columns, spacing: isRegular ? 18 : 12) {
                        ForEach(0..<12, id: \.self) { _ in
                            PolarSkeleton(cornerRadius: PolarRadii.poster)
                                .aspectRatio(2.0 / 3.0, contentMode: .fit)
                        }
                    }
                    .padding(.horizontal, gutter)
                    .padding(.vertical, PolarSpacing.md)
                } else if let errorMessage, rawItems.isEmpty {
                    PolarErrorState(
                        title: PolarL10n.string("apple_browse.loadCatalogFailed", defaultValue: "Couldn't Load Catalog"),
                        message: errorMessage,
                        icon: "wifi.exclamationmark",
                        isRetrying: loading,
                        onRetry: {
                            Task { await loadInitial() }
                        }
                    )
                    .padding(.top, 36)
                } else if filteredItems.isEmpty {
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
                } else {
                    VStack(alignment: .leading, spacing: PolarSpacing.md) {
                        LazyVGrid(columns: columns, spacing: isRegular ? 18 : 12) {
                            ForEach(Array(filteredItems.enumerated()), id: \.element.id) { index, card in
                                TitleDrawerButton(
                                    card: card,
                                    imageURL: card.poster ?? card.background,
                                    cornerRadius: PolarRadii.poster
                                ) {
                                    PosterCard(card: card, isSaved: model.isSaved(card.id))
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
                                    if index >= max(0, filteredItems.count - 6),
                                       hasMore,
                                       !loading,
                                       !loadingMore,
                                       seedId == nil {
                                        Task { await loadMore() }
                                    }
                                }
                            }
                            if loadingMore {
                                ForEach(0..<3, id: \.self) { _ in
                                    PolarSkeleton(cornerRadius: PolarRadii.poster)
                                        .aspectRatio(2.0 / 3.0, contentMode: .fit)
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
                        }
                    }
                    .opacity(loading ? 0.55 : 1.0)
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: loading)
                    }
                }
                .background(alignment: .top) {
                    if includeHeaderScrollProbe {
                        BrowseHeaderScrollOffsetProbe()
                    }
                }
            }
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
            .task(id: "\(era.rawValue)|\(minRating.rawValue)") {
                if hasClientRefinements && filteredItems.count < 12 && hasMore && !loading && seedId == nil {
                    var attempts = 0
                    while filteredItems.count < 12 && hasMore && attempts < 2 && !Task.isCancelled {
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
        guard let client = model.client else { return }
        requestToken += 1
        let token = requestToken
        loading = true
        loadingMore = false
        errorMessage = nil
        loadMoreError = nil
        hasMore = seedId == nil && (addonCatalog?.supportsSkip ?? true)
        defer {
            if token == requestToken {
                loading = false
            }
        }
        do {
            let fetched: [Card]
            if let seedId {
                fetched = try await client.recommend(kind: contentType, id: seedId)
            } else if let addon = addonCatalog {
                fetched = try await client.addonCatalog(
                    manifestUrl: addon.manifestUrl,
                    kind: addon.kind,
                    catalogId: addon.catalogId,
                    skip: 0,
                    genre: genre
                )
            } else {
                fetched = try await client.catalog(kind: contentType, id: catalogId, skip: 0, genre: genre)
            }
            guard token == requestToken, !Task.isCancelled else { return }
            let viewing = ViewingLimit.active(for: model)
            var nextSeen = Set<String>()
            let deduped = Self.filterUnseenWithArtwork(incoming: fetched, seenIds: &nextSeen)
            let allowed = await ViewingLimitCertificationResolver.shared.filterCards(deduped, limit: viewing, client: client)
            guard token == requestToken, !Task.isCancelled else { return }
            seenFetchedIds = nextSeen
            rawFetchedCount = fetched.count
            rawItems = allowed
            let canPage = seedId == nil && (addonCatalog?.supportsSkip ?? true)
            hasMore = canPage && fetched.count >= 15 && !deduped.isEmpty
        } catch {
            guard token == requestToken, !Task.isCancelled else { return }
            errorMessage = error.localizedDescription
            rawItems = []
            seenFetchedIds = []
            rawFetchedCount = 0
        }
    }

    private func loadMore() async {
        guard let client = model.client, !loading, !loadingMore, hasMore else { return }
        let token = requestToken
        loadingMore = true
        loadMoreError = nil
        defer {
            if token == requestToken {
                loadingMore = false
            }
        }
        let skip = UInt32(max(rawFetchedCount, rawItems.count))
        do {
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
            let viewing = ViewingLimit.active(for: model)
            rawFetchedCount += page.count
            let added = Self.filterUnseenWithArtwork(incoming: page, seenIds: &seenFetchedIds)
            let allowed = await ViewingLimitCertificationResolver.shared.filterCards(added, limit: viewing, client: client)
            guard token == requestToken, !Task.isCancelled else { return }
            if page.isEmpty || added.isEmpty {
                hasMore = false
            } else if !allowed.isEmpty {
                rawItems.append(contentsOf: allowed)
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
