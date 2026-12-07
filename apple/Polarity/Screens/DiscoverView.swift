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
        case .any: "Any Era"
        case .y2020s: "2020s"
        case .y2010s: "2010s"
        case .y2000s: "2000s"
        case .classic: "Pre-2000"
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
        case .any: "Any Rating"
        case .seven: "7.0+"
        case .eight: "8.0+"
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
        guard let raw = card.rating, let value = Double(raw) else { return false }
        return value >= threshold
    }
}

// MARK: - Discover Tab (Netflix-grade editorial restraint)

struct DiscoverView: View {
    @Bindable var model: AppModel
    @Environment(\.motionReduced) private var reduceMotion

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
    @State private var topInset: CGFloat = 100
    @Namespace private var chipGlass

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
        return catalogs.first(where: { $0.id == catalogId })?.title ?? "Trending"
    }

    private var hasNonDefaultRefinement: Bool {
        selectedAddonCatalog != nil || catalogId != "trending" || era != .any || minRating != .any
    }

    private var activeRefinementSummary: String? {
        var parts: [String] = []
        if let addon = selectedAddonCatalog {
            parts.append(addon.title)
        } else if catalogId != "trending" {
            parts.append(currentCatalogTitle)
        }
        if era != .any { parts.append(era.label) }
        if minRating != .any { parts.append("\(minRating.label) Rated") }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private var heroHeight: CGFloat {
        let width = min(pageWidth, 560) - 48
        let portraitHeight = max(300, (width * 499 / 345).rounded())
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
                VStack(spacing: 0) {
                    topChipsRow
                        .padding(.bottom, PolarSpacing.xs)
                    CatalogGridContent(
                        contentType: contentType,
                        catalogId: catalogId,
                        genre: selectedGenre,
                        seedId: nil,
                        addonCatalog: selectedAddonCatalog,
                        era: era,
                        minRating: minRating,
                        model: model,
                        onResetFilters: resetFilters
                    )
                }
            } else {
                editorialScrollView
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Discover")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Section("Catalog") {
                        ForEach(catalogs, id: \.id) { cat in
                            Button {
                                selectedAddonCatalog = nil
                                catalogId = cat.id
                            } label: {
                                if selectedAddonCatalog == nil && catalogId == cat.id {
                                    Label(cat.title, systemImage: "checkmark")
                                } else {
                                    Text(cat.title)
                                }
                            }
                        }
                    }

                    if !addonCatalogsForType.isEmpty {
                        Section("Add-ons") {
                            ForEach(addonCatalogsForType, id: \.self) { addon in
                                let label = addon.title.localizedCaseInsensitiveContains(addon.addonName) || addon.addonName.isEmpty
                                    ? addon.title
                                    : "\(addon.title) (\(addon.addonName))"
                                Button {
                                    selectedAddonCatalog = addon
                                    if let g = selectedGenre, !addon.genres.contains(g) {
                                        selectedGenre = nil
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

                    Picker("Era", selection: $era) {
                        ForEach(DiscoverEra.allCases) { opt in
                            Text(opt.label).tag(opt)
                        }
                    }

                    Picker("Minimum Rating", selection: $minRating) {
                        ForEach(DiscoverMinRating.allCases) { opt in
                            Text(opt.label).tag(opt)
                        }
                    }

                    if hasNonDefaultRefinement || selectedGenre != nil {
                        Divider()
                        Button("Reset Filters", role: .destructive) {
                            resetFilters()
                        }
                    }
                } label: {
                    Image(systemName: hasNonDefaultRefinement ? "line.3.horizontal.decrease.circle.fill" : "slider.horizontal.3")
                        .foregroundStyle(PolarColors.ink)
                }
                .accessibilityLabel("Filter and Sort")
            }

            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    model.showingSettings = true
                } label: {
                    Image(systemName: "gearshape")
                        .foregroundStyle(PolarColors.ink)
                }
                .accessibilityLabel("Settings")
            }
        }
        .fullScreenCover(isPresented: $showingCategories) {
            CategoriesGlassOverlay(
                title: contentType == "movie" ? "Movie Categories" : "Show Categories",
                genres: genres,
                selected: selectedGenre,
                onPick: { genre in
                    withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) {
                        selectedGenre = genre
                        showingCategories = false
                    }
                },
                onClose: {
                    showingCategories = false
                }
            )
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
        }
    }

    private var editorialScrollView: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 20) {
                topChipsRow

                if let card = heroCard {
                    NetflixHeroCard(
                        card: card,
                        model: model,
                        genreTag: selectedGenre,
                        isResumable: model.continueWatching.contains { $0.metaId == card.id },
                        isQuickPlaying: quickPlayingId == card.id,
                        onQuickPlay: {
                            Task { await quickPlay(card) }
                        }
                    )
                    .id(card.id)
                    .frame(height: heroHeight)
                    .padding(.horizontal, 24)
                } else if loadingHero {
                    PolarSkeleton(cornerRadius: PolarRadii.hero)
                        .frame(height: heroHeight)
                        .padding(.horizontal, 24)
                } else if let heroError {
                    PolarErrorState(
                        title: "Couldn't Load Discover",
                        message: heroError,
                        icon: "wifi.exclamationmark",
                        isRetrying: loadingHero,
                        onRetry: { Task { await loadEditorialHero() } }
                    )
                    .padding(.horizontal, 24)
                }

                let excluded: Set<String> = heroCard.map { [$0.id] } ?? []
                ForEach(editorialShelves, id: \.key) { shelf in
                    HomeShelfRow(
                        shelf: shelf,
                        model: model,
                        refreshNonce: refreshNonce,
                        excludeIds: excluded,
                        onQuickPlay: { card in
                            Task { await quickPlay(card) }
                        }
                    )
                }
            }
            .padding(.top, 4)
            .padding(.bottom, PolarSpacing.xl)
            .background(alignment: .top) {
                ArtTintWashView(tint: activeTint, reach: heroHeight + 240, overscroll: 240)
                    .offset(y: -240 - topInset)
            }
        }
        .scrollContentBackground(.hidden)
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size in
            pageWidth = size.width
            pageHeight = size.height
        }
        .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.top } action: { topInset = $0 }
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
                withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.7)) {
                    activeTint = extracted
                }
            }
        }
    }

    private var topChipsRow: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 10) {
                GlassChipGroup {
                    GlassChip(active: contentType == "movie", glass: ("movies", chipGlass), action: {
                        switchContentType("movie")
                    }) {
                        Text("Movies")
                    }

                    GlassChip(active: contentType == "series", glass: ("shows", chipGlass), action: {
                        switchContentType("series")
                    }) {
                        Text("Shows")
                    }

                    GlassChip(active: selectedGenre != nil, glass: ("categories", chipGlass), action: {
                        showingCategories = true
                    }) {
                        Text(selectedGenre ?? "Categories")
                            .contentTransition(.interpolate)
                        Image(systemName: "chevron.down")
                            .font(.polar(12, weight: .bold))
                    }
                }

                if let summary = activeRefinementSummary {
                    Button {
                        resetFilters()
                    } label: {
                        HStack(spacing: 6) {
                            Text(summary)
                                .font(.polar(.caption, weight: .semibold))
                            Image(systemName: "xmark")
                                .font(.polar(10, weight: .bold))
                        }
                        .foregroundStyle(PolarColors.ink)
                        .padding(.horizontal, 12)
                        .frame(minHeight: 44)
                        .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: PolarRadii.chip, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PolarRadii.chip, style: .continuous)
                                .strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.75)
                        )
                    }
                    .buttonStyle(PolarPressStyle())
                    .accessibilityLabel("Clear filter \(summary)")
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 2)
        }
        .scrollClipDisabled()
        .sensoryFeedback(.selection, trigger: contentType)
    }

    private func switchContentType(_ next: String) {
        guard next != contentType else { return }
        withAnimation(reduceMotion ? nil : PolarMotion.snappy) {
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
        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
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

// MARK: - Section / Genre / Catalog Destination (Netflix 1:1 for Genre Sections)

struct CatalogGridView: View {
    let destination: CatalogDestination
    @Bindable var model: AppModel

    @State private var era: DiscoverEra = .any
    @State private var minRating: DiscoverMinRating = .any

    private var hasRefinements: Bool {
        era != .any || minRating != .any
    }

    var body: some View {
        if let initialGenre = destination.genre, destination.seedId == nil {
            NetflixGenreSectionView(
                initialGenre: initialGenre,
                contentType: destination.contentType,
                model: model
            )
        } else {
            CatalogGridContent(
                contentType: destination.contentType,
                catalogId: destination.catalogId,
                genre: destination.genre,
                seedId: destination.seedId,
                era: era,
                minRating: minRating,
                model: model,
                onResetFilters: {
                    era = .any
                    minRating = .any
                }
            )
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle(destination.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if destination.seedId == nil {
                    ToolbarItem(placement: .topBarTrailing) {
                        Menu {
                            Picker("Era", selection: $era) {
                                ForEach(DiscoverEra.allCases) { opt in
                                    Text(opt.label).tag(opt)
                                }
                            }
                            Picker("Minimum Rating", selection: $minRating) {
                                ForEach(DiscoverMinRating.allCases) { opt in
                                    Text(opt.label).tag(opt)
                                }
                            }
                            if hasRefinements {
                                Divider()
                                Button("Reset Filters", role: .destructive) {
                                    era = .any
                                    minRating = .any
                                }
                            }
                        } label: {
                            Image(systemName: hasRefinements ? "line.3.horizontal.decrease.circle.fill" : "slider.horizontal.3")
                                .foregroundStyle(PolarColors.ink)
                        }
                        .accessibilityLabel("Filter catalog")
                    }
                }
            }
        }
    }
}

/// Netflix-faithful Genre / Category Section Page (`IMG_2915.PNG` & `IMG_2914.PNG`):
/// centered inline title, full-bleed ambient wash from top of screen, centered category pill (`Action ▾`),
/// tall bordered portrait Hero Card (`▶ Play Movie`/`▶ Play Show` + `+ My List`), and horizontal poster shelves.
private struct NetflixGenreSectionView: View {
    let initialGenre: String
    let contentType: String
    @Bindable var model: AppModel

    @Environment(\.motionReduced) private var reduceMotion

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

    init(initialGenre: String, contentType: String, model: AppModel) {
        self.initialGenre = initialGenre
        self.contentType = contentType
        self.model = model
        self._selectedGenre = State(initialValue: initialGenre)
    }

    private var heroHeight: CGFloat {
        let width = min(pageWidth, 560) - 48
        let portraitHeight = max(300, (width * 499 / 345).rounded())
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
            LazyVStack(alignment: .leading, spacing: 20) {
                // Centered category switcher pill (`IMG_2914.PNG`: crisp rounded white pill `Action ▾`)
                HStack {
                    Spacer()
                    Button {
                        showingCategories = true
                    } label: {
                        HStack(spacing: 6) {
                            Text(selectedGenre)
                                .font(.polar(.subheadline, weight: .semibold))
                            Image(systemName: "chevron.down")
                                .font(.polar(11, weight: .bold))
                        }
                        .foregroundStyle(PolarColors.pillInk)
                        .padding(.horizontal, 18)
                        .frame(minHeight: 40)
                        .background(PolarColors.pillLight, in: RoundedRectangle(cornerRadius: PolarRadii.chip, style: .continuous))
                    }
                    .buttonStyle(PosterPressStyle())
                    .accessibilityLabel("Category: \(selectedGenre)")
                    .accessibilityHint("Choose another category")
                    Spacer()
                }
                .padding(.top, 4)

                if let card = heroCard {
                    NetflixHeroCard(
                        card: card,
                        model: model,
                        genreTag: selectedGenre,
                        isResumable: model.continueWatching.contains { $0.metaId == card.id },
                        isQuickPlaying: quickPlayingId == card.id,
                        onQuickPlay: {
                            Task { await quickPlay(card) }
                        }
                    )
                    .id(card.id)
                    .frame(height: heroHeight)
                    .padding(.horizontal, 24)
                } else if loadingHero {
                    PolarSkeleton(cornerRadius: PolarRadii.hero)
                        .frame(height: heroHeight)
                        .padding(.horizontal, 24)
                } else if let heroError {
                    PolarErrorState(
                        title: "Couldn't Load \(selectedGenre)",
                        message: heroError,
                        icon: "wifi.exclamationmark",
                        isRetrying: loadingHero,
                        onRetry: { Task { await loadHero() } }
                    )
                    .padding(.horizontal, 24)
                }

                let excluded: Set<String> = heroCard.map { [$0.id] } ?? []
                ForEach(shelves, id: \.key) { shelf in
                    HomeShelfRow(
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
            .background(alignment: .top) {
                // Seamless top-right radial wash beginning behind status bar + navigation bar.
                ArtTintWashView(tint: activeTint, reach: heroHeight + 240, overscroll: 240)
                    .offset(y: -240 - topInset)
            }
        }
        .scrollContentBackground(.hidden)
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(contentType == "movie" ? "Movies" : "Shows")
        .navigationBarTitleDisplayMode(.inline)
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
                withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.7)) {
                    activeTint = extracted
                }
            }
        }
        .fullScreenCover(isPresented: $showingCategories) {
            CategoriesGlassOverlay(
                title: contentType == "movie" ? "Movie Categories" : "Show Categories",
                genres: availableGenres,
                selected: selectedGenre,
                onPick: { picked in
                    if let picked {
                        selectedGenre = picked
                    }
                    showingCategories = false
                },
                onClose: {
                    showingCategories = false
                }
            )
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

    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion

    private var columns: [GridItem] {
        let min = cardStyle.posterWidth - 2
        return [GridItem(.adaptive(minimum: min, maximum: min * 1.5), spacing: 10)]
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
                Color.clear
                    .frame(height: 0)
                    .id("discover.top")

                if loading && rawItems.isEmpty {
                    LazyVGrid(columns: columns, spacing: 12) {
                        ForEach(0..<12, id: \.self) { _ in
                            PolarSkeleton(cornerRadius: PolarRadii.poster)
                                .aspectRatio(2.0 / 3.0, contentMode: .fit)
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, PolarSpacing.md)
                } else if let errorMessage, rawItems.isEmpty {
                    PolarErrorState(
                        title: "Couldn't Load Catalog",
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
                        title: hasClientRefinements ? "No Matching Titles" : "No Titles Found",
                        message: hasClientRefinements
                            ? "Try widening the era or minimum rating filter."
                            : "Try a different genre or catalog.",
                        actionTitle: (onResetFilters != nil && (hasClientRefinements || genre != nil || addonCatalog != nil)) ? "Reset Filters" : nil,
                        actionIcon: "arrow.counterclockwise",
                        action: (onResetFilters != nil && (hasClientRefinements || genre != nil || addonCatalog != nil)) ? onResetFilters : nil,
                        secondaryTitle: (hasClientRefinements && hasMore && seedId == nil) ? "Load More Results" : nil,
                        secondaryAction: (hasClientRefinements && hasMore && seedId == nil) ? { Task { await loadMore() } } : nil
                    )
                    .padding(.top, 36)
                } else {
                    VStack(alignment: .leading, spacing: PolarSpacing.md) {
                        LazyVGrid(columns: columns, spacing: 12) {
                            ForEach(Array(filteredItems.enumerated()), id: \.element.id) { index, card in
                                TitleDrawerButton(
                                    card: card,
                                    imageURL: card.poster ?? card.background,
                                    cornerRadius: PolarRadii.poster
                                ) {
                                    PosterCard(card: card, isSaved: model.isSaved(card.id))
                                }
                                .accessibilityLabel(cardAccessibilityLabel(card))
                                .contextMenu {
                                    CardContextMenu(card: card, model: model)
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
                        .padding(.horizontal, 12)
                        .padding(.vertical, PolarSpacing.md)

                        if let loadMoreError, !loadingMore {
                            VStack(spacing: 8) {
                                Text("Couldn't load more titles (\(loadMoreError))")
                                    .font(.polar(.caption))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .multilineTextAlignment(.center)
                                Button("Retry") {
                                    Task { await loadMore() }
                                }
                                .buttonStyle(PolarGlassButtonStyle())
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, PolarSpacing.md)
                            .padding(.horizontal, PolarSpacing.md)
                        }
                    }
                    .opacity(loading ? 0.55 : 1.0)
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: loading)
                }
            }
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

    private func cardAccessibilityLabel(_ card: Card) -> String {
        var parts = [card.name]
        if let year = card.releaseInfo, !year.isEmpty { parts.append(year) }
        if let rating = card.rating, !rating.isEmpty { parts.append("Rating \(rating)") }
        return parts.joined(separator: ", ")
    }

    private func deduplicated(_ list: [Card]) -> [Card] {
        Self.appendUniqueWithArtwork(existing: [], incoming: list)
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

struct FilterChipLabel: View {
    let title: String
    let systemImage: String
    let active: Bool

    var body: some View {
        HStack(spacing: 5) {
            Image(systemName: systemImage)
                .font(.polar(.caption, weight: .semibold))
            Text(title)
                .font(.polar(.subheadline, weight: active ? .semibold : .medium))
            Image(systemName: "chevron.down")
                .font(.polar(.caption2, weight: .semibold))
        }
        .foregroundStyle(active ? PolarColors.pillInk : PolarColors.inkSecondary)
        .padding(.horizontal, 12)
        .frame(minHeight: 44)
        .background(
            active ? PolarColors.pillLight : PolarColors.surfaceElevated,
            in: Capsule()
        )
        .overlay(
            Capsule()
                .strokeBorder(active ? Color.clear : PolarColors.hairline, lineWidth: 0.75)
        )
        .contentShape(Capsule())
    }
}
