import PolarKit
import SwiftUI

/// Parses Stremio/TMDB runtime strings (e.g. `"128 min"`, `"2h 15m"`, `"45"`) into seconds.
func polarParseRuntimeSeconds(_ raw: String?) -> Double? {
    guard let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else { return nil }
    let lower = raw.lowercased()
    var totalMinutes = 0.0
    var matchedUnit = false
    if let hRegex = try? NSRegularExpression(pattern: #"(\d+)\s*h"#),
       let m = hRegex.firstMatch(in: lower, range: NSRange(lower.startIndex..., in: lower)),
       let r = Range(m.range(at: 1), in: lower), let hours = Double(lower[r]) {
        totalMinutes += hours * 60
        matchedUnit = true
    }
    if let mRegex = try? NSRegularExpression(pattern: #"(\d+)\s*m"#),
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
        let code = target.season.flatMap { s in target.episode.map { "S\(s):E\($0)" } }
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
        let target = client.playTargetForMovie(metaId: card.id)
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
            case .shows: return "Shows"
            case .movies: return "Movies"
            case .genre(let g, _): return g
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
    @Environment(\.motionReduced) private var reduceMotion

    @State private var filter: BrowseFilter = .all
    @State private var featured: [Card] = []
    @State private var selectedHeroIndex = 0
    @State private var loadingFeatured = true
    @State private var featuredError: String?
    @State private var refreshNonce = 0
    @State private var activeTint: ArtTint?
    @State private var showingCategories = false
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingId: String?
    @State private var pageWidth: CGFloat = 393
    @State private var pageHeight: CGFloat = 852
    @Namespace private var chipGlass
    /// Total scroll view top content inset (`safeAreaTop + 106pt`) so ambient wash starts behind status bar.
    @State private var topInset: CGFloat = 165
    /// Frosted backdrop opacity (0 at top, 1 scrolled).
    @State private var headerFill: Double = 0
    /// Direction-gated Netflix header collapse state (44pt hysteresis).
    @State private var isHeaderCollapsed = false
    @State private var showingNotifications = false
    @State private var openSettingsOnDismiss = false

    /// Exact Netflix tall portrait hero proportion (`345 : 499`), inset 24 pt,
    /// capped in compact landscape so it never blows up to 2× viewport height.
    private var heroHeight: CGFloat {
        let width = min(pageWidth, 560) - 48
        let portraitHeight = max(300, (width * 499 / 345).rounded())
        return min(portraitHeight, max(280, (pageHeight * 0.72).rounded()))
    }

    private static let fallbackGenres = [
        "Action", "Adventure", "Animation", "Comedy", "Crime",
        "Documentary", "Drama", "Fantasy", "Horror", "Mystery",
        "Romance", "Sci-Fi", "Thriller",
    ]

    private var availableGenres: [String] {
        guard let client = model.client else { return Self.fallbackGenres }
        if let kind = filter.contentType {
            let scoped = client.browseGenres(kind: kind)
            return scoped.isEmpty ? Self.fallbackGenres : scoped
        }
        var seen = Set<String>()
        let merged = (client.browseGenres(kind: "series") + client.browseGenres(kind: "movie"))
            .filter { seen.insert($0).inserted }
            .sorted()
        return merged.isEmpty ? Self.fallbackGenres : merged
    }

    private var displayedFeatured: [Card] {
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
        return list[min(selectedHeroIndex, list.count - 1)]
    }

    /// Netflix mobile rhythm: predominantly crisp vertical poster shelves; cap horizontal landscape shelves to at most 1.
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

        // Keep at most 1 landscape shelf on Home (preferring the first "Because you watched…" shelf) so Home stays crisp & vertical like Netflix.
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
        let genres = model.client?.browseGenres(kind: kind) ?? Self.fallbackGenres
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

    private var filteredContinueWatching: [Resume] {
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

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 20) {
                if model.accountStatus.hasUnopenedSecrets {
                    lockedSecretsBanner
                        .padding(.horizontal, 12)
                }

                heroSection

                if model.settings.showContinueWatching, !filteredContinueWatching.isEmpty {
                    continueWatchingSection
                }

                ForEach(displayedShelves, id: \.key) { shelf in
                    HomeShelfRow(
                        shelf: shelf,
                        model: model,
                        refreshNonce: refreshNonce,
                        onQuickPlay: { card in
                            Task { await quickPlay(card) }
                        }
                    )
                }
            }
            .padding(.top, 14)
            .padding(.bottom, PolarSpacing.xl)
            .background(alignment: .top) {
                // Seamless Netflix top-right radial wash starting behind status bar + header, fading to OLED #000000.
                ArtTintWashView(tint: activeTint, reach: heroHeight + 240, overscroll: 240)
                    .offset(y: -240 - topInset)
            }
        }
        .contentMargins(.top, 106, for: .scrollContent)
        .contentMargins(.top, 52, for: .scrollIndicators)
        .scrollContentBackground(.hidden)
        .background(PolarColors.canvas.ignoresSafeArea())
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size in
            pageWidth = size.width
            pageHeight = size.height
        }
        .modifier(BrowseHeaderScrollTracker(
            backdropFill: $headerFill,
            isCollapsed: $isHeaderCollapsed,
            contentTopInset: $topInset
        ))
        .overlay(alignment: .top) {
            PolarCollapsingBrowseHeader(
                isCollapsed: isHeaderCollapsed,
                backdropFill: headerFill,
                leading: {
                    HStack(spacing: 10) {
                        PolarWordmark()
                            .frame(height: filter.badgeTitle == nil ? 36 : 28)
                            .accessibilityLabel("Polarity")
                        if let subtitle = filter.badgeTitle {
                            Text(subtitle)
                                .font(.polar(22, weight: .bold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                                .transition(.opacity)
                        }
                    }
                    .animation(.easeOut(duration: 0.18), value: filter.badgeTitle)
                },
                trailing: {
                    HStack(spacing: 8) {
                        BrowseHeaderIconButton(icon: "arrow.down.to.line", label: "Downloads", badge: hasActiveDownloads) {
                            model.pendingLibrarySection = "Downloads"
                            model.selectedTab = .library
                        }
                        BrowseHeaderIconButton(icon: "bell", label: "Notifications") {
                            showingNotifications = true
                        }
                        BrowseHeaderIconButton(icon: "gearshape", label: "Settings") {
                            model.showingSettings = true
                        }
                        .accessibilityIdentifier("nav.settings")
                    }
                },
                pills: {
                    browseChipsBar
                }
            )
        }
        .toolbar(.hidden, for: .navigationBar)
        .sheet(isPresented: $showingNotifications, onDismiss: {
            if openSettingsOnDismiss {
                openSettingsOnDismiss = false
                model.showingSettings = true
            }
        }) {
            NotificationsSheetView(model: model) {
                openSettingsOnDismiss = true
            }
            .presentationDetents([.large])
            .presentationDragIndicator(.visible)
            .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .refreshable {
            refreshNonce += 1
            await model.syncNow()
            model.reloadLocalState()
            await loadFeatured()
        }
        .onChange(of: model.pendingHomeFilter, initial: true) { _, start in
            guard let start else { return }
            filter = start == "series" ? .shows : .movies
            model.pendingHomeFilter = nil
        }
        .task(id: "\(model.indexSource)|\(filter.queryKey)|\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)") {
            selectedHeroIndex = 0
            await loadFeatured()
        }
        .task(id: currentHeroCard?.id) {
            guard let card = currentHeroCard else { return }
            let cardId = card.id
            let artURL = card.background ?? card.poster
            if let extracted = await ArtTintExtractor.shared.tint(for: artURL) {
                guard !Task.isCancelled, currentHeroCard?.id == cardId else { return }
                withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.85)) {
                    activeTint = extracted
                }
            }
            guard !Task.isCancelled else { return }
            let list = displayedFeatured
            if list.count > 1 {
                let nextIndex = (selectedHeroIndex + 1) % list.count
                if let nextURL = list[nextIndex].background ?? list[nextIndex].poster {
                    _ = await ImagePipeline.shared.load(urlString: nextURL, maxPixelSize: 1200)
                }
            }
        }
        .fullScreenCover(isPresented: $showingCategories) {
            CategoriesGlassOverlay(
                title: filter.contentType == "series"
                    ? "Show Categories"
                    : filter.contentType == "movie"
                        ? "Movie Categories"
                        : "Categories",
                genres: availableGenres,
                selected: filter.activeGenre,
                onPick: { genre in
                    withAnimation(reduceMotion ? nil : .easeOut(duration: 0.22)) {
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

    // MARK: Browse Filter Chips (Shows · Movies · Categories ▾)

    private var browseChipsBar: some View {
        let activeGenre = filter.activeGenre
        let scopedKind = filter.contentType
        return ScrollView(.horizontal, showsIndicators: false) {
            GlassChipGroup {
                if filter != .all {
                    GlassChip(active: false, square: true, glass: ("clear", chipGlass), action: {
                        withAnimation(reduceMotion ? nil : PolarMotion.snappy) { filter = .all }
                    }) {
                        Image(systemName: "xmark")
                            .font(.polar(15, weight: .semibold))
                    }
                    .accessibilityLabel("Clear filter")
                }

                if filter == .all || scopedKind == "series" {
                    GlassChip(active: scopedKind == "series", glass: ("shows", chipGlass), action: {
                        withAnimation(reduceMotion ? nil : PolarMotion.snappy) {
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
                        Text("Shows")
                    }
                }

                if filter == .all || scopedKind == "movie" {
                    GlassChip(active: scopedKind == "movie", glass: ("movies", chipGlass), action: {
                        withAnimation(reduceMotion ? nil : PolarMotion.snappy) {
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
                        Text("Movies")
                    }
                }

                GlassChip(active: activeGenre != nil, glass: ("categories", chipGlass), action: {
                    withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) { showingCategories = true }
                }) {
                    Text(activeGenre ?? "Categories")
                        .contentTransition(.interpolate)
                    Image(systemName: "chevron.down")
                        .font(.polar(11, weight: .bold))
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 4)
        }
        .scrollClipDisabled()
        .sensoryFeedback(.selection, trigger: filter)
    }

    private var lockedSecretsBanner: some View {
        Button {
            model.showingSettings = true
        } label: {
            HStack(spacing: 10) {
                Image(systemName: "lock.trianglebadge.exclamationmark.fill")
                    .foregroundStyle(.orange)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Sealed Keys & Add-ons Locked")
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                    Text("Enter your passphrase in Settings → Account to unlock your synced add-ons.")
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                Spacer()
                Image(systemName: "chevron.right")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .padding(12)
            .background(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(PolarColors.surface)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(Color.orange.opacity(0.32), lineWidth: 0.75)
            )
        }
        .buttonStyle(.plain)
    }

    // MARK: Netflix Tall Portrait Hero Card (Zero Carousel Dots)

    private var heroAutoplayAllowed: Bool {
        model.settings.heroAutoplay
            && !reduceMotion
            && model.selectedTab == .home
            && drawer?.isPresented != true
            && !showingCategories
            && !showingNotifications
            && !model.showingSettings
            && quickPlayRequest == nil
    }

    private func heroAutoplayKey(count: Int) -> String {
        "\(heroAutoplayAllowed)|\(count)|\(selectedHeroIndex)"
    }

    @ViewBuilder
    private var heroSection: some View {
        let items = displayedFeatured
        if !items.isEmpty {
            TabView(selection: $selectedHeroIndex) {
                ForEach(Array(items.enumerated()), id: \.element.id) { index, card in
                    NetflixHeroCard(
                        card: card,
                        model: model,
                        genreTag: filter.activeGenre,
                        isResumable: model.continueWatching.contains { $0.metaId == card.id },
                        isQuickPlaying: quickPlayingId == card.id,
                        onQuickPlay: {
                            Task { await quickPlay(card) }
                        }
                    )
                    .padding(.horizontal, 24)
                    .tag(index)
                }
            }
            .tabViewStyle(.page(indexDisplayMode: .never))
            .frame(height: heroHeight)
            .accessibilityAdjustableAction { direction in
                guard items.count > 1 else { return }
                withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.35)) {
                    switch direction {
                    case .increment:
                        selectedHeroIndex = (selectedHeroIndex + 1) % items.count
                    case .decrement:
                        selectedHeroIndex = (selectedHeroIndex - 1 + items.count) % items.count
                    @unknown default:
                        break
                    }
                }
            }
            .task(id: heroAutoplayKey(count: items.count)) {
                guard heroAutoplayAllowed, items.count > 1 else { return }
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(8))
                    guard !Task.isCancelled else { return }
                    withAnimation(.easeInOut(duration: 0.45)) {
                        selectedHeroIndex = (selectedHeroIndex + 1) % items.count
                    }
                }
            }
        } else if loadingFeatured {
            PolarSkeleton(cornerRadius: PolarRadii.hero)
                .frame(height: heroHeight)
                .padding(.horizontal, 24)
        } else if let featuredError {
            PolarErrorState(
                title: "Couldn't Load Featured Titles",
                message: featuredError,
                icon: "wifi.exclamationmark",
                isRetrying: loadingFeatured,
                onRetry: {
                    Task { await loadFeatured() }
                }
            )
            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.hero, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.hero, style: .continuous)
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
            )
            .padding(.horizontal, 24)
        }
    }

    // MARK: Continue Watching Section

    private var continueWatchingSection: some View {
        let items = filteredContinueWatching
        return VStack(alignment: .leading, spacing: 10) {
            Text("Continue Watching")
                .font(.polar(19, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(spacing: 12) {
                    ForEach(items, id: \.videoId) { item in
                        ContinueWatchingCard(
                            item: item,
                            model: model,
                            isLaunching: quickPlayingId == item.videoId,
                            onResume: {
                                Task { await quickPlayResume(item) }
                            }
                        )
                    }
                }
                .padding(.horizontal, 12)
            }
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
        let code = item.season.flatMap { s in item.episode.map { "S\(s):E\($0)" } }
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

    private func loadFeatured() async {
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
                        featured = []
                        featuredError = error.localizedDescription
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
                    if !Task.isCancelled {
                        featured = []
                        featuredError = err.localizedDescription
                    }
                } else {
                    featured = []
                }
            }
            loadingFeatured = false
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
        let sArr = Array(await ViewingLimitCertificationResolver.shared.filterCards(sRaw, limit: viewing, client: client).prefix(4))
        let mArr = Array(await ViewingLimitCertificationResolver.shared.filterCards(mRaw, limit: viewing, client: client).prefix(4))
        guard !Task.isCancelled else { return }
        let merged = interleave(sArr, mArr, limit: 6)
        if !merged.isEmpty {
            featured = merged
        } else if case .failure(let err) = sRes, case .failure = mRes {
            featuredError = err.localizedDescription
        } else {
            featured = []
        }
        loadingFeatured = false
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

// MARK: - Continue Watching Card (Apple TV progressive-blur card with Title Logo & `•••` menu)

private struct ContinueWatchingCard: View {
    let item: Resume
    @Bindable var model: AppModel
    let isLaunching: Bool
    let onResume: () -> Void

    @Environment(\.titleDrawer) private var drawer
    @State private var hapticCount = 0
    @State private var resolvedLogoURL: String?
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

        ZStack {
            AppleTVContinueWatchingCard(
                title: item.name,
                metadata: metadataLine,
                imageURL: artURL,
                logoURL: resolvedLogoURL,
                progress: item.progressFraction
            ) {
                CardContextMenu(
                    card: item.asCard,
                    model: model,
                    resume: item,
                    onQuickPlay: onResume
                )
            }
            .frame(width: 276)

            if isLaunching {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(Color.black.opacity(0.42))
                    .overlay(
                        ProgressView()
                            .controlSize(.regular)
                            .tint(.white)
                    )
                    .allowsHitTesting(false)
            }
        }
        .frame(width: 276)
        .trackScreenFrame(box)
        .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        .onTapGesture {
            guard !isLaunching else { return }
            hapticCount += 1
            onResume()
        }
        .contextMenu {
            CardContextMenu(
                card: item.asCard,
                model: model,
                resume: item,
                onQuickPlay: onResume
            )
        }
        .accessibilityElement(children: .contain)
        .accessibilityAction(named: "Resume \(item.name)") {
            guard !isLaunching else { return }
            onResume()
        }
        .accessibilityAction(named: "Open Details") {
            let frame = box.frame
            let origin = frame.width > 1
                ? TitleDrawerOrigin(frame: frame, imageURL: artURL, cornerRadius: 16, box: box)
                : nil
            drawer?.open(card: item.asCard, origin: origin)
        }
        .opacity(box.hidden ? 0 : 1)
        .task(id: item.metaId) {
            guard resolvedLogoURL == nil, let client = model.client else { return }
            if let meta = try? await client.meta(kind: item.kind, id: item.metaId),
               let logo = meta.card.logo, !logo.isEmpty {
                resolvedLogoURL = logo
            }
        }
        .sensoryFeedback(.impact(flexibility: .soft), trigger: hapticCount)
    }
}

/// Shared Netflix-exact tall portrait hero card (`345:499`, `14pt` radius, `0.75pt` white@20% border,
/// `40pt` capsule Play & My List pills, centered title logo) used by Home, Discover, Genre Sections, and Anime.
struct NetflixHeroCard: View {
    let card: Card
    @Bindable var model: AppModel
    var anime: AnimeCard? = nil
    var genreTag: String? = nil
    var isResumable: Bool = false
    var isQuickPlaying: Bool = false
    let onQuickPlay: () -> Void

    @Environment(\.titleDrawer) private var drawer
    @State private var hapticCount = 0
    @State private var box = ScreenFrameBox()
    @State private var heroRatings: TitleRatings?
    @State private var heroRatingsCardId: String?

    var body: some View {
        let saved = model.isSaved(card.id)
        let artURL = card.background ?? card.poster
        let playTitle = isResumable
            ? "Resume"
            : (card.kind == "series" ? "Play Show" : "Play Movie")

        ZStack(alignment: .bottom) {
            PolarImage(url: artURL, maxPixelSize: 1200)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()

            LinearGradient(
                stops: [
                    .init(color: .clear, location: 0.42),
                    .init(color: Color.black.opacity(0.42), location: 0.66),
                    .init(color: Color.black.opacity(0.78), location: 0.85),
                    .init(color: Color.black.opacity(0.92), location: 1.00),
                ],
                startPoint: .top,
                endPoint: .bottom
            )

            VStack(spacing: 14) {
                PolarTitleLogo(
                    logoURL: card.logo,
                    backdropURL: artURL,
                    title: card.name,
                    spot: .hero,
                    maxHeight: 96,
                    alignment: .center
                )
                .frame(maxWidth: 268, alignment: .center)

                HStack(spacing: 7) {
                    Text(card.kind == "series" ? "Show" : "Movie")
                        .fontWeight(.bold)
                    if let genreTag, !genreTag.isEmpty {
                        Text("•").foregroundStyle(.white.opacity(0.55))
                        Text(genreTag)
                    }
                    if let year = card.releaseInfo, !year.isEmpty {
                        Text("•").foregroundStyle(.white.opacity(0.55))
                        Text(year)
                            .monospacedDigit()
                    }
                    if model.settings.ratingsEnabled, model.settings.ratingsImdb, let rating = card.rating, !rating.isEmpty {
                        Text("•").foregroundStyle(.white.opacity(0.55))
                        HStack(spacing: 3) {
                            Image(systemName: "star.fill")
                                .font(.polar(10))
                                .foregroundStyle(PolarColors.imdbGold)
                            Text(rating)
                                .fontWeight(.semibold)
                                .monospacedDigit()
                        }
                    }
                }
                .font(.polar(14, weight: .regular))
                .foregroundStyle(.white.opacity(0.92))
                .lineLimit(1)

                if model.settings.ratingsEnabled,
                   model.settings.ratingsOnHero,
                   heroRatingsCardId == card.id,
                   let heroRatings {
                    RatingPillsRow(ratings: heroRatings, settings: model.settings, onArtwork: true)
                        .frame(maxWidth: .infinity)
                }

                HStack(spacing: 8) {
                    HeroGlassButton(prominent: true, action: {
                        hapticCount += 1
                        onQuickPlay()
                    }) {
                        if isQuickPlaying {
                            ProgressView()
                                .controlSize(.small)
                                .tint(.black)
                        } else {
                            Image(systemName: "play.fill")
                                .font(.polar(15, weight: .bold))
                        }
                        Text(playTitle)
                            .font(.polar(15.5, weight: .semibold))
                            .lineLimit(1)
                            .minimumScaleFactor(0.85)
                    }
                    .disabled(isQuickPlaying)
                    .accessibilityLabel("\(playTitle) \(card.name)")

                    HeroGlassButton(prominent: false, action: {
                        hapticCount += 1
                        model.toggleLibrary(card: card)
                    }) {
                        Image(systemName: saved ? "checkmark" : "plus")
                            .font(.polar(16, weight: .semibold))
                            .contentTransition(.symbolEffect(.replace))
                        Text("My List")
                            .font(.polar(15.5, weight: .semibold))
                            .lineLimit(1)
                            .minimumScaleFactor(0.85)
                    }
                    .accessibilityLabel(saved ? "Remove \(card.name) from My List" : "Add \(card.name) to My List")
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 16)
        }
        .clipShape(RoundedRectangle(cornerRadius: PolarRadii.hero, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.hero, style: .continuous)
                .strokeBorder(Color.white.opacity(0.20), lineWidth: 0.75)
        )
        .shadow(color: .black.opacity(0.42), radius: 14, y: 8)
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
        .contentShape(RoundedRectangle(cornerRadius: PolarRadii.hero, style: .continuous))
        .onTapGesture {
            openDrawer(artURL: artURL)
        }
        .contextMenu {
            CardContextMenu(card: card, model: model, onQuickPlay: onQuickPlay)
        }
        .accessibilityElement(children: .contain)
        .accessibilityAction(named: "Open Details") {
            openDrawer(artURL: artURL)
        }
        .opacity(box.hidden ? 0 : 1)
        .sensoryFeedback(.impact(flexibility: .soft), trigger: hapticCount)
    }

    private func openDrawer(artURL: String?) {
        let frame = box.frame
        let origin = frame.width > 1
            ? TitleDrawerOrigin(frame: frame, imageURL: artURL, cornerRadius: PolarRadii.hero, box: box)
            : nil
        drawer?.open(card: card, anime: anime, origin: origin)
    }
}

// MARK: - Netflix Collapsing Browse Header (`#129` 60fps Sub-Pixel Spec)

/// Direction-gated, hysteresis-switched (`44pt`) Netflix header scroll state machine.
/// Drives `backdropFill` (0→1 over `y = 6..40pt`), `isCollapsed` (44pt scroll delta), and `contentTopInset`.
struct BrowseHeaderScrollTracker: ViewModifier {
    @Binding var backdropFill: Double
    @Binding var isCollapsed: Bool
    @Binding var contentTopInset: CGFloat

    @State private var lastScrollY: CGFloat = 0
    @State private var direction: Int = 0 // +1 down, -1 up
    @State private var directionAnchorY: CGFloat = 0

    private struct Metrics: Equatable {
        let scrollY: CGFloat
        let maxScrollY: CGFloat
        let topInset: CGFloat
    }

    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content.onScrollGeometryChange(for: Metrics.self) { geo in
                let scrollY = geo.contentOffset.y + geo.contentInsets.top
                let maxY = max(0, geo.contentSize.height - geo.containerSize.height + geo.contentInsets.top + geo.contentInsets.bottom)
                return Metrics(scrollY: scrollY, maxScrollY: maxY, topInset: geo.contentInsets.top)
            } action: { _, m in
                if abs(m.topInset - contentTopInset) > 0.5 { contentTopInset = m.topInset }

                let nextFill = min(1.0, max(0.0, Double(m.scrollY - 6) / 34.0))
                if abs(nextFill - backdropFill) > 0.015 || nextFill == 0 || nextFill == 1 {
                    backdropFill = nextFill
                }

                // Always expand near top and during pull-to-refresh.
                if m.scrollY <= 12 {
                    if isCollapsed { isCollapsed = false }
                    direction = 0
                    directionAnchorY = max(0, m.scrollY)
                    lastScrollY = m.scrollY
                    return
                }

                // Ignore bottom rubber-band bounce so hitting page bottom never pops header open.
                if m.scrollY >= m.maxScrollY - 2 && m.maxScrollY > 80 {
                    lastScrollY = m.scrollY
                    return
                }

                let step = m.scrollY - lastScrollY
                if step > 0.5 {
                    if direction != 1 { direction = 1; directionAnchorY = lastScrollY }
                    if !isCollapsed, m.scrollY > 44, (m.scrollY - directionAnchorY) >= 44 {
                        isCollapsed = true
                        directionAnchorY = m.scrollY
                    }
                } else if step < -0.5 {
                    if direction != -1 { direction = -1; directionAnchorY = lastScrollY }
                    if isCollapsed, (directionAnchorY - m.scrollY) >= 44 {
                        isCollapsed = false
                        directionAnchorY = m.scrollY
                    }
                }
                lastScrollY = m.scrollY
            }
        } else {
            content
        }
    }
}

/// Shared Netflix-exact collapsing header overlay (`106pt` expanded ↔ `52pt` collapsed below safe area).
/// Top row scales `1.0 → 0.93` anchored to top-leading/top-trailing; pills tuck `-48pt` upward behind the top row
/// at `0.85` scale with asymmetric opacity (`0.18s` collapse / `0.24s + 0.06s` expand) on a `.spring(duration: 0.60, bounce: 0.0)` curve.
struct PolarCollapsingBrowseHeader<Leading: View, Trailing: View, Pills: View>: View {
    let isCollapsed: Bool
    let backdropFill: Double
    @ViewBuilder let leading: () -> Leading
    @ViewBuilder let trailing: () -> Trailing
    @ViewBuilder let pills: () -> Pills

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    private var geometryAnimation: Animation {
        reduceMotion ? .easeInOut(duration: 0.15) : .spring(duration: 0.60, bounce: 0.0)
    }

    private var pillsOpacityAnimation: Animation {
        if reduceMotion { return .easeInOut(duration: 0.15) }
        return isCollapsed
            ? .easeOut(duration: 0.18)
            : .easeOut(duration: 0.24).delay(0.06)
    }

    var body: some View {
        ZStack(alignment: .top) {
            // Frosted neutral OLED backdrop (`zIndex 0`):
            // The `Color.clear` spacer anchors inside the top safe area (`52pt` collapsed / `106pt` expanded),
            // while its `.background` ignores the top safe area so the frosted bar spans seamlessly from
            // `y = 0` (behind Dynamic Island / status bar) down to the exact bottom edge of the header.
            Color.clear
                .frame(height: isCollapsed ? 52 : 106)
                .frame(maxWidth: .infinity)
                .background {
                    Group {
                        if reduceTransparency {
                            PolarColors.canvas
                        } else {
                            ZStack {
                                Rectangle().fill(.ultraThinMaterial)
                                Color.black.opacity(colorScheme == .dark ? 0.74 : 0)
                                if colorScheme == .light {
                                    PolarColors.canvas.opacity(0.90)
                                }
                            }
                        }
                    }
                    .opacity(backdropFill)
                    .ignoresSafeArea(edges: .top)
                }
                .animation(geometryAnimation, value: isCollapsed)
                .allowsHitTesting(false)
                .zIndex(0)

            // Filter pills row (`zIndex 1`): tucks cleanly BEHIND the top row as header collapses.
            pills()
                .frame(height: 54, alignment: .center)
                .padding(.top, 52)
                .offset(y: (isCollapsed && !reduceMotion) ? -48 : 0)
                .scaleEffect((isCollapsed && !reduceMotion) ? 0.85 : 1.0, anchor: .top)
                .animation(geometryAnimation, value: isCollapsed)
                .opacity(isCollapsed ? 0 : 1)
                .animation(pillsOpacityAnimation, value: isCollapsed)
                .allowsHitTesting(!isCollapsed)
                .zIndex(1)

            // Top chrome row (`zIndex 2`): wordmark/title + monochrome action icons scale 1.0 → 0.93.
            HStack(alignment: .center, spacing: 8) {
                leading()
                    .scaleEffect((isCollapsed && !reduceMotion) ? 0.93 : 1.0, anchor: .topLeading)
                Spacer(minLength: 8)
                trailing()
                    .scaleEffect((isCollapsed && !reduceMotion) ? 0.93 : 1.0, anchor: .topTrailing)
            }
            .padding(.leading, 16)
            .padding(.trailing, 10)
            .frame(height: 52)
            .animation(geometryAnimation, value: isCollapsed)
            .zIndex(2)
        }
    }
}

/// Monochrome `44×44` browse header icon button matching Netflix's `21pt` regular glyph proportions.
struct BrowseHeaderIconButton: View {
    let icon: String
    let label: String
    var badge: Bool = false
    let action: () -> Void

    @Environment(\.polarAccent) private var accent

    var body: some View {
        Button(action: action) {
            ZStack(alignment: .topTrailing) {
                Image(systemName: icon)
                    .font(.polar(21, weight: .regular))
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
                if badge {
                    Circle()
                        .fill(accent)
                        .frame(width: 7, height: 7)
                        .offset(x: -9, y: 10)
                }
            }
        }
        .buttonStyle(PolarPressStyle())
        .accessibilityLabel(label)
    }
}

/// The Polarity wordmark bundled with the app (tightly trimmed 3× Retina PNG adapted to light/dark appearance).
struct PolarWordmark: View {
    private static let image: UIImage? = Bundle.main.path(forResource: "polarity-white", ofType: "png").flatMap(UIImage.init(contentsOfFile:))

    var body: some View {
        if let image = Self.image {
            Image(uiImage: image)
                .renderingMode(.template)
                .resizable()
                .aspectRatio(contentMode: .fit)
                .foregroundStyle(PolarColors.ink)
        } else {
            Text("Polarity")
                .font(.polar(26, weight: .heavy))
                .foregroundStyle(PolarColors.ink)
        }
    }
}

/// Browse chips in Liquid Glass (iOS 26+) or deep-veiled frosted pill on earlier iOS (`11pt` radius, `44pt` height).
struct GlassChip<Label: View>: View {
    let active: Bool
    var square: Bool = false
    var glass: (String, Namespace.ID)? = nil
    let action: () -> Void
    @ViewBuilder let label: () -> Label
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.chip, style: .continuous)
        let content = HStack(spacing: 5) { label() }
            .font(.polar(15, weight: .semibold))
            .foregroundStyle(PolarColors.ink)
            .padding(.horizontal, square ? 0 : 15)
            .frame(minWidth: square ? 44 : nil, minHeight: 44)
            .contentShape(shape)

        if #available(iOS 26.0, *), !reduceTransparency {
            Button(action: action) { content }
                .buttonStyle(.plain)
                .glassEffect(active ? .regular.tint(PolarColors.ink.opacity(0.22)).interactive() : .regular.interactive(), in: shape)
                .modifier(GlassIdentity(glass: glass))
                .accessibilityAddTraits(active ? .isSelected : [])
        } else {
            Button(action: action) {
                content.background {
                    shape.fill(.ultraThinMaterial)
                        .overlay(shape.fill(colorScheme == .dark ? Color.black.opacity(0.45) : Color.clear))
                        .overlay(shape.fill(PolarColors.ink.opacity(active ? 0.22 : 0.08)))
                        .overlay(shape.strokeBorder(PolarColors.ink.opacity(active ? 0.42 : 0.22), lineWidth: 0.75))
                }
            }
            .buttonStyle(PosterPressStyle())
            .accessibilityAddTraits(active ? .isSelected : [])
        }
    }
}

struct GlassChipGroup<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        if #available(iOS 26.0, *) {
            GlassEffectContainer(spacing: 8) {
                HStack(spacing: 8) { content() }
            }
        } else {
            HStack(spacing: 8) { content() }
        }
    }
}

private struct GlassIdentity: ViewModifier {
    let glass: (String, Namespace.ID)?

    func body(content: Content) -> some View {
        if #available(iOS 26.0, *), let glass {
            content.glassEffectID(glass.0, in: glass.1)
        } else {
            content
        }
    }
}

private struct HeroGlassButton<Label: View>: View {
    let prominent: Bool
    let action: () -> Void
    @ViewBuilder let label: () -> Label
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    var body: some View {
        let content = HStack(spacing: 7) { label() }
            .foregroundStyle(prominent ? Color.black : Color.white)
            .frame(maxWidth: .infinity)
            .frame(height: 40)
            .contentShape(Capsule())

        if #available(iOS 26.0, *), !reduceTransparency {
            Button(action: action) { content }
                .buttonStyle(.plain)
                .glassEffect(prominent ? .regular.tint(.white).interactive() : .regular.interactive(), in: Capsule())
        } else {
            Button(action: action) {
                content.background {
                    if prominent {
                        Capsule().fill(Color.white)
                    } else {
                        Capsule().fill(.ultraThinMaterial)
                            .overlay(Capsule().fill(Color.black.opacity(0.42)))
                            .overlay(Capsule().strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75))
                    }
                }
            }
            .buttonStyle(PosterPressStyle())
        }
    }
}

/// Full-screen deep OLED dark blurred-glass Categories chooser matching `ListOverlay.tsx` and Netflix iOS.
struct CategoriesGlassOverlay: View {
    let title: String
    let genres: [String]
    let selected: String?
    let onPick: (String?) -> Void
    let onClose: () -> Void
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @State private var pickCount = 0

    var body: some View {
        ScrollView(showsIndicators: false) {
            VStack(spacing: 4) {
                Text(title.uppercased())
                    .font(.polar(.caption, weight: .bold))
                    .tracking(1.4)
                    .foregroundStyle(.white.opacity(0.48))
                    .padding(.bottom, 10)

                categoryButton("All Categories", isSelected: selected == nil) {
                    pickCount += 1
                    onPick(nil)
                }
                ForEach(genres, id: \.self) { genre in
                    categoryButton(genre, isSelected: selected == genre) {
                        pickCount += 1
                        onPick(genre)
                    }
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.top, 56)
            .padding(.bottom, 24)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 0) {
                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.polar(22, weight: .semibold))
                        .foregroundStyle(.black)
                        .frame(width: 58, height: 58)
                        .background(Color.white, in: Circle())
                        .shadow(color: .black.opacity(0.35), radius: 14, y: 6)
                }
                .buttonStyle(PosterPressStyle())
                .padding(.top, 20)
                .padding(.bottom, 16)
                .accessibilityLabel("Close Categories")
            }
            .frame(maxWidth: .infinity)
            .background(
                LinearGradient(
                    stops: [
                        .init(color: .clear, location: 0),
                        .init(color: Color.black.opacity(0.78), location: 0.35),
                        .init(color: Color.black.opacity(0.96), location: 1),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .ignoresSafeArea(edges: .bottom)
            )
        }
        .background {
            Group {
                if reduceTransparency {
                    Color.black
                } else {
                    Rectangle()
                        .fill(.ultraThinMaterial)
                        .overlay(Color.black.opacity(0.86))
                }
            }
            .ignoresSafeArea()
            .onTapGesture(perform: onClose)
        }
        .accessibilityAddTraits(.isModal)
        .sensoryFeedback(.selection, trigger: pickCount)
    }

    private func categoryButton(_ label: String, isSelected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Text(label)
                    .font(.polar(isSelected ? 24 : 19, weight: isSelected ? .bold : .medium))
                    .foregroundStyle(isSelected ? .white : .white.opacity(0.60))
                if isSelected {
                    Image(systemName: "checkmark")
                        .font(.polar(16, weight: .bold))
                        .foregroundStyle(.white)
                }
            }
            .padding(.vertical, 11)
            .padding(.horizontal, 24)
            .frame(minHeight: 44)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }
}

struct HomeShelfRow: View {
    let shelf: Shelf
    @Bindable var model: AppModel
    let refreshNonce: Int
    var showSeeAll: Bool = true
    var excludeIds: Set<String> = []
    var onQuickPlay: ((Card) -> Void)? = nil
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion

    @State private var cards: [Card] = []
    @State private var loaded = false

    private var displayedCards: [Card] {
        guard !excludeIds.isEmpty else { return cards }
        let filtered = cards.filter { !excludeIds.contains($0.id) }
        return filtered.isEmpty ? cards : filtered
    }

    var body: some View {
        Group {
            if !loaded || !displayedCards.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Text(shelf.title)
                            .font(.polar(19, weight: .bold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        Spacer()
                        if showSeeAll, shelf.kind == .catalog {
                            NavigationLink(
                                value: CatalogDestination(
                                    title: shelf.title,
                                    contentType: shelf.contentType,
                                    catalogId: shelf.catalogId,
                                    genre: shelf.genre
                                )
                            ) {
                                HStack(spacing: 3) {
                                    Text("See All")
                                    Image(systemName: "chevron.right")
                                        .font(.polar(.caption, weight: .semibold))
                                }
                                .font(.polar(.subheadline, weight: .medium))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .frame(minHeight: 36)
                            }
                            .accessibilityLabel("See all \(shelf.title)")
                        }
                    }
                    .padding(.horizontal, 12)

                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: 8) {
                            if !loaded {
                                ForEach(0..<5, id: \.self) { _ in
                                    PolarSkeleton(cornerRadius: shelf.shape == .landscape ? PolarRadii.card : PolarRadii.poster)
                                        .frame(
                                            width: shelf.shape == .landscape ? 228 : cardStyle.posterWidth,
                                            height: shelf.shape == .landscape ? 128 : (cardStyle.posterWidth * 1.5).rounded()
                                        )
                                }
                            } else {
                                ForEach(displayedCards, id: \.id) { card in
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
                                            .frame(width: 236)
                                        } else {
                                            PosterCard(
                                                card: card,
                                                isSaved: model.isSaved(card.id)
                                            )
                                            .frame(width: cardStyle.posterWidth)
                                        }
                                    }
                                    .accessibilityLabel(cardAccessibilityLabel(card))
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
                        .padding(.horizontal, 12)
                    }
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

    private func cardAccessibilityLabel(_ card: Card) -> String {
        var parts = [card.name]
        if let year = card.releaseInfo, !year.isEmpty { parts.append(year) }
        if let rating = card.rating, !rating.isEmpty { parts.append("Rating \(rating)") }
        return parts.joined(separator: ", ")
    }
}

/// Shared native context menu for poster, landscape, hero, and Continue Watching cards.
struct CardContextMenu: View {
    let card: Card
    @Bindable var model: AppModel
    var resume: Resume? = nil
    var onQuickPlay: (() -> Void)? = nil

    @Environment(\.titleDrawer) private var drawer
    @Environment(\.openURL) private var openURL

    var body: some View {
        let saved = model.isSaved(card.id)

        if let onQuickPlay {
            Button {
                onQuickPlay()
            } label: {
                Label(resume != nil ? "Resume" : "Play", systemImage: "play.fill")
            }
        }

        if let drawer {
            Button {
                drawer.open(card: card)
            } label: {
                Label(card.kind == "series" ? "Go to Show" : "Go to Movie", systemImage: "info.circle")
            }
        }

        Divider()

        if let resume {
            Button {
                model.markWatched(resume: resume)
            } label: {
                Label("Mark as Watched", systemImage: "checkmark.circle")
            }

            Button(role: .destructive) {
                model.removeFromContinueWatching(metaId: resume.metaId)
            } label: {
                Label("Remove from Continue Watching", systemImage: "xmark.circle")
            }

            Divider()
        } else if card.kind == "movie" {
            let watched = model.watchHistory.contains { $0.metaId == card.id }
            Button {
                if watched {
                    model.markUnwatched(videoId: card.id)
                } else {
                    let entry = Resume(
                        metaId: card.id,
                        videoId: card.id,
                        kind: card.kind,
                        name: card.name,
                        poster: card.poster,
                        background: card.background,
                        season: nil,
                        episode: nil,
                        episodeTitle: nil,
                        position: 1,
                        duration: 1,
                        streamJson: "",
                        updatedAt: UInt64(Date().timeIntervalSince1970 * 1000)
                    )
                    model.markWatched(resume: entry)
                }
            } label: {
                Label(
                    watched ? "Mark as Unwatched" : "Mark as Watched",
                    systemImage: watched ? "arrow.uturn.backward.circle" : "checkmark.circle"
                )
            }
        }

        Button(role: saved ? .destructive : nil) {
            model.toggleLibrary(card: card)
        } label: {
            Label(
                saved ? "Remove from Watchlist" : "Add to Watchlist",
                systemImage: saved ? "bookmark.slash" : "bookmark"
            )
        }

        if !model.playlists.isEmpty {
            Menu {
                ForEach(model.playlists, id: \.id) { playlist in
                    let included = playlist.items.contains { $0.id == card.id }
                    Button {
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
                Label("Playlists", systemImage: "text.badge.plus")
            }
        }

        if card.id.hasPrefix("tt") {
            Divider()
            if let imdbURL = URL(string: "https://www.imdb.com/title/\(card.id)/") {
                ShareLink(item: imdbURL, subject: Text(card.name)) {
                    Label("Share", systemImage: "square.and.arrow.up")
                }
                Button {
                    openURL(imdbURL)
                } label: {
                    Label("Open on IMDb", systemImage: "arrow.up.right.square")
                }
            }
            if card.kind == "movie", let lbURL = URL(string: "https://letterboxd.com/imdb/\(card.id)/") {
                Button {
                    openURL(lbURL)
                } label: {
                    Label("Open on Letterboxd", systemImage: "arrow.up.right.square")
                }
            }
        }
    }
}
