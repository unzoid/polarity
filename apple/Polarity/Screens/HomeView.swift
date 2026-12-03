import PolarKit
import SwiftUI

struct HomeView: View {
    enum BrowseFilter: Equatable {
        case all
        case shows
        case movies
        case genre(String)

        var contentType: String? {
            switch self {
            case .shows: return "series"
            case .movies: return "movie"
            case .all, .genre: return nil
            }
        }

        var badgeTitle: String? {
            switch self {
            case .all: return nil
            case .shows: return "Shows"
            case .movies: return "Movies"
            case .genre(let g): return g
            }
        }
    }

    @Bindable var model: AppModel
    @Environment(\.titleDrawer) private var drawer

    @State private var filter: BrowseFilter = .all
    @State private var featured: [Card] = []
    @State private var selectedHeroIndex = 0
    @State private var loadingFeatured = true
    @State private var refreshNonce = 0
    @State private var activeTint: ArtTint?
    @State private var showingCategories = false
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var pageWidth: CGFloat = 393
    @Namespace private var chipGlass
    @Environment(\.motionReduced) private var reduceMotion
    /// The bar over the page (status bar + the header): the page's colour starts at the top of the screen.
    @State private var topInset: CGFloat = 114
    /// How far the header has taken its backing (0 at the top of the page, 1 scrolled).
    @State private var headerFill: Double = 0
    @State private var showingNotifications = false

    /// The featured card as Netflix's: 345 × 498 on a 393 pt screen, inset 24 pt (`.ph-hero`).
    private var heroHeight: CGFloat {
        let width = min(pageWidth, 560) - 48
        return (width * 498 / 345).rounded()
    }

    private static let browseGenres = [
        "Action", "Adventure", "Animation", "Comedy", "Crime",
        "Documentary", "Drama", "Fantasy", "Horror", "Mystery",
        "Romance", "Sci-Fi", "Thriller",
    ]

    private var displayedFeatured: [Card] {
        switch filter {
        case .all:
            return featured
        case .shows:
            return featured.filter { $0.kind == "series" }
        case .movies:
            return featured.filter { $0.kind == "movie" }
        case .genre:
            return featured
        }
    }

    private var currentHeroCard: Card? {
        let list = displayedFeatured
        guard !list.isEmpty else { return nil }
        return list[min(selectedHeroIndex, list.count - 1)]
    }

    private var displayedShelves: [Shelf] {
        switch filter {
        case .all:
            return model.shelves
        case .shows:
            return model.shelves.filter { $0.contentType == "series" }
        case .movies:
            return model.shelves.filter { $0.contentType == "movie" }
        case .genre(let genre):
            return [
                Shelf(key: "genre:series:popular:\(genre)", kind: .catalog, contentType: "series", catalogId: "popular", genre: genre, seedId: nil, title: "Popular \(genre) Shows", shape: .poster),
                Shelf(key: "genre:movie:popular:\(genre)", kind: .catalog, contentType: "movie", catalogId: "popular", genre: genre, seedId: nil, title: "Popular \(genre) Movies", shape: .poster),
                Shelf(key: "genre:series:top:\(genre)", kind: .catalog, contentType: "series", catalogId: "top_rated", genre: genre, seedId: nil, title: "Top Rated \(genre) Shows", shape: .poster),
                Shelf(key: "genre:movie:top:\(genre)", kind: .catalog, contentType: "movie", catalogId: "top_rated", genre: genre, seedId: nil, title: "Top Rated \(genre) Movies", shape: .poster),
            ]
        }
    }

    var body: some View {
        ScrollView {
                LazyVStack(alignment: .leading, spacing: PolarSpacing.lg) {
                    if model.accountStatus.hasUnopenedSecrets {
                        lockedSecretsBanner
                            .padding(.horizontal, PolarSpacing.md)
                            .padding(.top, PolarSpacing.xs)
                    }

                    browseChipsBar

                    heroSection

                    if filter == .all, model.settings.showContinueWatching, !model.continueWatching.isEmpty {
                        continueWatchingSection
                            .transition(.polarRise(reduced: reduceMotion))
                    }

                    ForEach(displayedShelves, id: \.key) { shelf in
                        HomeShelfRow(shelf: shelf, model: model, refreshNonce: refreshNonce)
                            .transition(.polarRise(reduced: reduceMotion))
                    }
                }
                .padding(.bottom, PolarSpacing.xl)
                .background(alignment: .top) {
                    // The page's colour, from the top of the screen (under the bar) to the foot of the featured
                    // card; it scrolls away with the page. Above it, for a pull to refresh, the same colour.
                    VStack(spacing: 0) {
                        (activeTint?.darkColor ?? PolarColors.canvas)
                            .frame(height: 400)
                            .animation(.easeInOut(duration: 0.9), value: activeTint)
                        ArtTintWashView(tint: activeTint, reach: heroHeight + 260)
                    }
                    .offset(y: -400 - topInset)
                }
            }
            .scrollContentBackground(.hidden)
            .background(PolarColors.canvas.ignoresSafeArea())
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { pageWidth = $0 }
            .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.top } action: { topInset = $0 }
            .modifier(HeaderFillTracker(fill: $headerFill))
        .safeAreaInset(edge: .top, spacing: 0) {
            HomeHeaderBar(
                subtitle: filter.badgeTitle,
                tint: activeTint,
                fill: headerFill,
                onDownloads: {
                    model.pendingLibrarySection = "Downloads"
                    model.selectedTab = .library
                },
                onNotifications: { showingNotifications = true },
                onSettings: { model.showingSettings = true }
            )
        }
        .toolbar(.hidden, for: .navigationBar)
        .sheet(isPresented: $showingNotifications) {
            NotificationsSheetView(model: model)
                .presentationDetents([.large])
                .presentationDragIndicator(.visible)
                .preferredColorScheme(.dark)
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
        .task(id: "\(model.indexSource)|\(filter.badgeTitle ?? "all")") {
            selectedHeroIndex = 0
            await loadFeatured()
        }
        .task(id: currentHeroCard?.id) {
            guard let card = currentHeroCard else { return }
            let artURL = card.background ?? card.poster
            if let extracted = await ArtTintExtractor.shared.tint(for: artURL) {
                withAnimation(.easeInOut(duration: 0.85)) {
                    activeTint = extracted
                }
            }
        }
        .overlay {
            if showingCategories {
                CategoriesGlassOverlay(
                    genres: Self.browseGenres,
                    selected: {
                        if case .genre(let g) = filter { return g }
                        return nil
                    }(),
                    onPick: { genre in
                        withAnimation(.easeOut(duration: 0.22)) {
                            filter = genre.map(BrowseFilter.genre) ?? .all
                            showingCategories = false
                        }
                    },
                    onClose: {
                        withAnimation(.easeOut(duration: 0.2)) {
                            showingCategories = false
                        }
                    }
                )
                .transition(.opacity.combined(with: .scale(scale: 0.985)))
            }
        }
        .fullScreenCover(item: $quickPlayRequest) { request in
            SourcesOverlayView(request: request, model: model)
        }
    }

    // MARK: Browse Filter Chips (Shows · Movies · Categories ▾)

    private var browseChipsBar: some View {
        let activeGenre: String? = {
            if case .genre(let g) = filter { return g }
            return nil
        }()
        return ScrollView(.horizontal, showsIndicators: false) {
            GlassChipGroup {
                if filter != .all {
                    GlassChip(active: false, square: true, glass: ("clear", chipGlass), action: {
                        withAnimation(PolarMotion.snappy) { filter = .all }
                    }) {
                        Image(systemName: "xmark")
                            .font(.polar(15, weight: .semibold))
                    }
                    .accessibilityLabel("Clear filter")
                }

                GlassChip(active: filter == .shows, glass: ("shows", chipGlass), action: {
                    withAnimation(PolarMotion.snappy) { filter = filter == .shows ? .all : .shows }
                }) {
                    Text("Shows")
                }

                GlassChip(active: filter == .movies, glass: ("movies", chipGlass), action: {
                    withAnimation(PolarMotion.snappy) { filter = filter == .movies ? .all : .movies }
                }) {
                    Text("Movies")
                }

                GlassChip(active: activeGenre != nil, glass: ("categories", chipGlass), action: {
                    withAnimation(.easeOut(duration: 0.2)) { showingCategories = true }
                }) {
                    Text(activeGenre ?? "Categories")
                        .contentTransition(.interpolate)
                    Image(systemName: "chevron.down")
                        .font(.polar(12, weight: .bold))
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
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(PolarColors.surfaceElevated)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .strokeBorder(Color.orange.opacity(0.35), lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
    }

    // MARK: Netflix/Polarity Tall Portrait Hero Card

    private func heroAutoplayKey(count: Int) -> String {
        "\(model.settings.heroAutoplay)|\(count)|\(selectedHeroIndex)|\(drawer?.isPresented == true)"
    }

    @ViewBuilder
    private var heroSection: some View {
        let items = displayedFeatured
        if !items.isEmpty {
            TabView(selection: $selectedHeroIndex) {
                ForEach(Array(items.enumerated()), id: \.element.id) { index, card in
                    HeroBannerCard(
                        card: card,
                        model: model,
                        onQuickPlay: {
                            Task { await quickPlay(card) }
                        }
                    )
                    .padding(.horizontal, 24)
                    .tag(index)
                }
            }
            .tabViewStyle(.page(indexDisplayMode: .never))
            .frame(height: heroHeight + 24)
            .task(id: heroAutoplayKey(count: items.count)) {
                // Hero Banner Autoplay: the next featured title every eight seconds, restarting after a swipe.
                guard model.settings.heroAutoplay, items.count > 1 else { return }
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(8))
                    guard !Task.isCancelled else { return }
                    withAnimation(.easeInOut(duration: 0.45)) {
                        selectedHeroIndex = (selectedHeroIndex + 1) % items.count
                    }
                }
            }
        } else if loadingFeatured {
            PolarSkeleton(cornerRadius: 18)
                .frame(height: heroHeight)
                .padding(.horizontal, 24)
                .padding(.bottom, 24)
        }
    }

    private var continueWatchingSection: some View {
        VStack(alignment: .leading, spacing: PolarSpacing.sm) {
            Text("Continue Watching")
                .font(.polar(.title3, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, PolarSpacing.md)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(spacing: PolarSpacing.sm) {
                    ForEach(model.continueWatching, id: \.videoId) { item in
                        TitleDrawerButton(
                            card: item.asCard,
                            imageURL: item.background ?? item.poster,
                            cornerRadius: PolarRadii.card
                        ) {
                            LandscapeCard(
                                title: item.name,
                                subtitle: item.episodeSubtitle,
                                imageURL: item.background ?? item.poster,
                                progress: item.progressFraction
                            )
                            .frame(width: 248)
                        }
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }
    }

    /// The featured card's Play: a movie, or a show from where you are (its next or resumed episode).
    private func quickPlay(_ card: Card) async {
        guard let client = model.client else { return }
        if card.kind == "series", let target = try? await client.playTargetForSeries(metaId: card.id) {
            let episodes = (try? await client.meta(kind: card.kind, id: card.id))?.episodes ?? []
            let code = target.season.flatMap { s in target.episode.map { "S\(s):E\($0)" } }
            quickPlayRequest = SourceSheetRequest(
                card: card,
                videoId: target.videoId,
                subtitle: code.map { c in target.episodeTitle.map { "\(c) · \($0)" } ?? c },
                season: target.season,
                episode: target.episode,
                episodeTitle: target.episodeTitle,
                resumeAt: target.resumeAt ?? 0,
                episodes: episodes,
                autoStart: model.settings.autoPickSource
            )
        } else {
            let target = client.playTargetForMovie(metaId: card.id)
            quickPlayRequest = SourceSheetRequest(
                card: card,
                videoId: target.videoId,
                resumeAt: target.resumeAt ?? 0,
                autoStart: model.settings.autoPickSource
            )
        }
    }

    private func loadFeatured() async {
        guard let client = model.client else { return }
        loadingFeatured = featured.isEmpty

        if case .genre(let genre) = filter {
            async let seriesTask = try? client.catalog(kind: "series", id: "popular", skip: 0, genre: genre)
            async let moviesTask = try? client.catalog(kind: "movie", id: "popular", skip: 0, genre: genre)
            let sArr = Array((await seriesTask ?? []).filter { $0.background != nil || $0.poster != nil }.prefix(4))
            let mArr = Array((await moviesTask ?? []).filter { $0.background != nil || $0.poster != nil }.prefix(4))
            featured = interleave(sArr, mArr, limit: 6)
            loadingFeatured = false
            return
        }

        async let seriesTask = try? client.catalog(kind: "series", id: "trending", skip: 0, genre: nil)
        async let moviesTask = try? client.catalog(kind: "movie", id: "trending", skip: 0, genre: nil)
        let sArr = Array((await seriesTask ?? []).filter { $0.background != nil || $0.poster != nil }.prefix(4))
        let mArr = Array((await moviesTask ?? []).filter { $0.background != nil || $0.poster != nil }.prefix(4))
        featured = interleave(sArr, mArr, limit: 6)
        loadingFeatured = false
    }

    private func interleave(_ a: [Card], _ b: [Card], limit: Int) -> [Card] {
        var out: [Card] = []
        for i in 0..<max(a.count, b.count) {
            if i < a.count { out.append(a[i]) }
            if out.count >= limit { break }
            if i < b.count { out.append(b[i]) }
            if out.count >= limit { break }
        }
        return out
    }
}

/// Netflix/Polarity tall featured hero card: full-bleed artwork, smooth bottom vignette,
/// centered title logo (with bold typography fallback), `Show ✦ Year ✦ ★ Rating`, and
/// equal-width Play + My List pills. Tapping the card opens the Netflix Title Drawer zooming from this card.
private struct HeroBannerCard: View {
    let card: Card
    @Bindable var model: AppModel
    let onQuickPlay: () -> Void

    @Environment(\.titleDrawer) private var drawer
    @State private var hapticCount = 0
    @State private var box = ScreenFrameBox()
    @State private var heroRatings: TitleRatings?

    var body: some View {
        let saved = model.isSaved(card.id)
        let artURL = card.background ?? card.poster

        ZStack(alignment: .bottom) {
            PolarImage(url: artURL, maxPixelSize: 1200)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()

            LinearGradient(
                stops: [
                    .init(color: .clear, location: 0.42),
                    .init(color: Color.black.opacity(0.32), location: 0.64),
                    .init(color: Color.black.opacity(0.84), location: 1.0),
                ],
                startPoint: .top,
                endPoint: .bottom
            )

            VStack(spacing: 12) {
                if let logo = card.logo, !logo.isEmpty {
                    HeroTitleLogo(url: logo, fallbackTitle: card.name)
                } else {
                    Text(card.name)
                        .font(.polar(32, weight: .heavy))
                        .tracking(-0.6)
                        .foregroundStyle(.white)
                        .multilineTextAlignment(.center)
                        .lineLimit(2)
                        .shadow(color: .black.opacity(0.55), radius: 10, y: 2)
                }

                // Metadata line with Polarity's ✦ star separator
                HStack(spacing: 7) {
                    Text(card.kind == "series" ? "Show" : "Movie")
                        .fontWeight(.bold)
                    if let year = card.releaseInfo, !year.isEmpty {
                        Text("✦").font(.polar(9))
                        Text(year)
                    }
                    if model.settings.ratingsEnabled, model.settings.ratingsImdb, let rating = card.rating, !rating.isEmpty {
                        Text("✦").font(.polar(9))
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
                .font(.polar(.subheadline))
                .foregroundStyle(.white.opacity(0.92))
                .lineLimit(1)

                if model.settings.ratingsEnabled, model.settings.ratingsOnHero, let heroRatings {
                    RatingPillsRow(ratings: heroRatings, settings: model.settings)
                        .fixedSize(horizontal: true, vertical: false)
                }

                HStack(spacing: 10) {
                    HeroGlassButton(prominent: true, action: {
                        hapticCount += 1
                        onQuickPlay()
                    }) {
                        Image(systemName: "play.fill")
                            .font(.polar(16, weight: .bold))
                        Text(card.kind == "series" ? "Play Show" : "Play")
                            .font(.polar(17, weight: .semibold))
                    }

                    HeroGlassButton(prominent: false, action: {
                        hapticCount += 1
                        model.toggleLibrary(card: card)
                    }) {
                        Image(systemName: saved ? "checkmark" : "plus")
                            .font(.polar(17, weight: .semibold))
                            .contentTransition(.symbolEffect(.replace))
                        Text("My List")
                            .font(.polar(17, weight: .semibold))
                    }
                    .accessibilityLabel(saved ? "Remove from My List" : "Add to My List")
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 16)
        }
        .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75)
        )
        .shadow(color: .black.opacity(0.4), radius: 15, y: 10)
        .trackScreenFrame(box)
        .task(id: "\(card.id)|\(model.settings.ratingsOnHero && model.settings.ratingsEnabled)") {
            guard model.settings.ratingsOnHero, model.settings.ratingsEnabled, heroRatings == nil,
                  card.id.hasPrefix("tt"), let client = model.client else { return }
            heroRatings = await client.ratings(imdbId: card.id, kind: card.kind)
        }
        .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        .onTapGesture {
            let frame = box.frame
            let origin = frame.width > 1
                ? TitleDrawerOrigin(frame: frame, imageURL: artURL, cornerRadius: 18, box: box)
                : nil
            drawer?.open(card: card, origin: origin)
        }
        .opacity(box.hidden ? 0 : 1)
        .sensoryFeedback(.impact(flexibility: .soft), trigger: hapticCount)
    }
}

/// Home's bar (`TabHeader` in `src/phone/Header.tsx`): the Polarity wordmark on the left (and the chosen kind or
/// genre beside it), Downloads, the bell and Settings on the right. Clear over the page at its top; scrolled, it
/// takes a frosted backing in the page's colour.
private struct HomeHeaderBar: View {
    let subtitle: String?
    let tint: ArtTint?
    let fill: Double
    let onDownloads: () -> Void
    let onNotifications: () -> Void
    let onSettings: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            PolarWordmark()
                .frame(height: 40)
                .padding(.leading, -4)
                .accessibilityLabel("Polarity")
            if let subtitle {
                Text(subtitle)
                    .font(.polar(20, weight: .bold))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                    .transition(.opacity.combined(with: .move(edge: .leading)))
            }
            Spacer(minLength: 8)
            headerButton("arrow.down.to.line", label: "Downloads", action: onDownloads)
            headerButton("bell", label: "Notifications", action: onNotifications)
            headerButton("gearshape", label: "Settings", action: onSettings)
                .accessibilityIdentifier("nav.settings")
        }
        .padding(.leading, 16)
        .padding(.trailing, 6)
        .frame(height: 52)
        .background {
            ZStack {
                Rectangle().fill(.ultraThinMaterial)
                (tint?.darkColor ?? PolarColors.canvas).opacity(0.55)
            }
            .opacity(fill)
            .ignoresSafeArea(edges: .top)
        }
        .animation(.easeOut(duration: 0.2), value: subtitle)
    }

    private func headerButton(_ icon: String, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.polar(21, weight: .regular))
                .foregroundStyle(.white)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}

/// The white Polarity wordmark bundled with the app.
struct PolarWordmark: View {
    private static let image: UIImage? = Bundle.main.path(forResource: "polarity-white", ofType: "png").flatMap(UIImage.init(contentsOfFile:))

    var body: some View {
        if let image = Self.image {
            Image(uiImage: image)
                .resizable()
                .aspectRatio(contentMode: .fit)
        } else {
            Text("Polarity")
                .font(.polar(22, weight: .heavy))
                .foregroundStyle(.white)
        }
    }
}

/// The header's backing follows the page's scroll over its first 56 pt (`useCollapse`). iOS 18 reads it from the
/// scroll view; earlier systems keep the bar clear.
private struct HeaderFillTracker: ViewModifier {
    @Binding var fill: Double

    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content.onScrollGeometryChange(for: Double.self) { geo in
                Double(min(1, max(0, (geo.contentOffset.y + geo.contentInsets.top) / 56)))
            } action: { _, next in
                if abs(next - fill) > 0.02 || next == 0 || next == 1 { fill = next }
            }
        } else {
            content
        }
    }
}

/// Home's browse chips in Liquid Glass, as Netflix's are on iOS 26: rounded rectangles of clear glass, the
/// chosen one lit. Earlier systems get a frosted chip.
private struct GlassChip<Label: View>: View {
    let active: Bool
    var square: Bool = false
    /// Its identity in the chips' glass, so a chip that comes or goes melts out of its neighbour.
    var glass: (String, Namespace.ID)? = nil
    let action: () -> Void
    @ViewBuilder let label: () -> Label
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let content = HStack(spacing: 6) { label() }
            .font(.polar(16, weight: .semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, square ? 0 : 16)
            .frame(width: square ? 44 : nil, height: 44)
            .contentShape(shape)

        if #available(iOS 26.0, *), !reduceTransparency {
            Button(action: action) { content }
                .buttonStyle(.plain)
                .glassEffect(active ? .regular.tint(.white.opacity(0.28)).interactive() : .regular.interactive(), in: shape)
                .modifier(GlassIdentity(glass: glass))
                .accessibilityAddTraits(active ? .isSelected : [])
        } else {
            Button(action: action) {
                content.background {
                    shape.fill(.ultraThinMaterial)
                        .overlay(shape.fill(Color.white.opacity(active ? 0.24 : 0.06)))
                        .overlay(shape.strokeBorder(Color.white.opacity(active ? 0.5 : 0.16), lineWidth: 0.75))
                }
            }
            .buttonStyle(PosterPressStyle())
            .accessibilityAddTraits(active ? .isSelected : [])
        }
    }
}

/// The chips' glass, joined on iOS 26 so a chip coming or going melts out of the one beside it.
private struct GlassChipGroup<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        if #available(iOS 26.0, *) {
            GlassEffectContainer(spacing: 10) {
                HStack(spacing: 10) { content() }
            }
        } else {
            HStack(spacing: 10) { content() }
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

/// The featured card's two buttons, in Liquid Glass as Netflix's are on iOS 26: Play a bright, white-tinted
/// glass, My List clear glass over the art. Earlier systems get the white pill and a frosted one.
private struct HeroGlassButton<Label: View>: View {
    let prominent: Bool
    let action: () -> Void
    @ViewBuilder let label: () -> Label
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    var body: some View {
        let content = HStack(spacing: 8) { label() }
            .foregroundStyle(prominent ? Color.black : Color.white)
            .frame(maxWidth: .infinity)
            .frame(height: 46)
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
                            .overlay(Capsule().strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75))
                    }
                }
            }
            .buttonStyle(PosterPressStyle())
        }
    }
}

private struct HeroTitleLogo: View {
    let url: String
    let fallbackTitle: String
    @State private var image: UIImage?
    @State private var failed = false

    var body: some View {
        Group {
            if let image {
                Image(uiImage: image)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .frame(maxWidth: 260, maxHeight: 82)
                    .shadow(color: .black.opacity(0.5), radius: 10, y: 2)
            } else if failed {
                Text(fallbackTitle)
                    .font(.polar(32, weight: .heavy))
                    .tracking(-0.6)
                    .foregroundStyle(.white)
                    .multilineTextAlignment(.center)
                    .lineLimit(2)
                    .shadow(color: .black.opacity(0.55), radius: 10, y: 2)
            } else {
                Color.clear.frame(height: 54)
            }
        }
        .task(id: url) {
            failed = false
            let loaded = await ImagePipeline.shared.load(urlString: url, maxPixelSize: 600)
            if !Task.isCancelled {
                image = loaded
                failed = (loaded == nil)
            }
        }
    }
}

/// Full-screen dark blurred-glass Categories chooser matching `ListOverlay.tsx`.
private struct CategoriesGlassOverlay: View {
    let genres: [String]
    let selected: String?
    let onPick: (String?) -> Void
    let onClose: () -> Void
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    var body: some View {
        ZStack {
            Group {
                if reduceTransparency {
                    Color.black.opacity(0.94)
                } else {
                    Rectangle()
                        .fill(.ultraThinMaterial)
                        .overlay(Color.black.opacity(0.72))
                }
            }
            .ignoresSafeArea()

            VStack(spacing: 0) {
                ScrollView(showsIndicators: false) {
                    VStack(spacing: 6) {
                        categoryButton("All Categories", isSelected: selected == nil) {
                            onPick(nil)
                        }
                        ForEach(genres, id: \.self) { genre in
                            categoryButton(genre, isSelected: selected == genre) {
                                onPick(genre)
                            }
                        }
                    }
                    .padding(.top, 76)
                    .padding(.bottom, 130)
                }
            }

            VStack {
                Spacer()
                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.polar(22, weight: .semibold))
                        .foregroundStyle(.black)
                        .frame(width: 58, height: 58)
                        .background(Color.white, in: Circle())
                        .shadow(color: .black.opacity(0.35), radius: 14, y: 6)
                }
                .buttonStyle(.plain)
                .padding(.bottom, 28)
                .accessibilityLabel("Close Categories")
            }
        }
    }

    private func categoryButton(_ label: String, isSelected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.polar(isSelected ? 23 : 19, weight: isSelected ? .bold : .medium))
                .foregroundStyle(isSelected ? .white : .white.opacity(0.62))
                .padding(.vertical, 11)
                .padding(.horizontal, 24)
        }
        .buttonStyle(.plain)
    }
}

private struct HomeShelfRow: View {
    let shelf: Shelf
    @Bindable var model: AppModel
    let refreshNonce: Int
    @Environment(\.polarCardStyle) private var cardStyle

    @State private var cards: [Card] = []
    @State private var loaded = false

    var body: some View {
        Group {
            if !loaded || !cards.isEmpty {
                VStack(alignment: .leading, spacing: PolarSpacing.sm) {
                    HStack {
                        Text(shelf.title)
                            .font(.polar(.title3, weight: .bold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        Spacer()
                        if shelf.kind == .catalog {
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
                            }
                        }
                    }
                    .padding(.horizontal, PolarSpacing.md)

                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: PolarSpacing.sm) {
                            if !loaded {
                                ForEach(0..<5, id: \.self) { _ in
                                    PolarSkeleton()
                                        .frame(
                                            width: shelf.shape == .landscape ? 228 : cardStyle.posterWidth,
                                            height: shelf.shape == .landscape ? 128 : cardStyle.posterWidth * 1.5 - 5
                                        )
                                }
                            } else {
                                ForEach(cards, id: \.id) { card in
                                    TitleDrawerButton(
                                        card: card,
                                        imageURL: shelf.shape == .landscape ? (card.background ?? card.poster) : (card.poster ?? card.background),
                                        cornerRadius: shelf.shape == .landscape ? PolarRadii.card : 8
                                    ) {
                                        if shelf.shape == .landscape {
                                            LandscapeCard(
                                                title: card.name,
                                                subtitle: card.releaseInfo,
                                                imageURL: card.background ?? card.poster,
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
                                    .contextMenu {
                                        CardContextMenu(card: card, model: model)
                                    }
                                }
                            }
                        }
                        .padding(.horizontal, PolarSpacing.md)
                    }
                }
            }
        }
        .task(id: "\(shelf.key)|\(refreshNonce)|\(model.indexSource)") {
            guard let client = model.client else { return }
            do {
                switch shelf.kind {
                case .catalog:
                    cards = try await client.catalog(
                        kind: shelf.contentType,
                        id: shelf.catalogId,
                        skip: 0,
                        genre: shelf.genre
                    )
                case .because:
                    if let seedId = shelf.seedId {
                        cards = try await client.recommend(kind: shelf.contentType, id: seedId)
                    }
                }
            } catch {
                cards = []
            }
            withAnimation(.smooth(duration: 0.35)) { loaded = true }
        }
    }
}

struct CardContextMenu: View {
    let card: Card
    @Bindable var model: AppModel

    var body: some View {
        let saved = model.isSaved(card.id)
        Button {
            model.toggleLibrary(card: card)
        } label: {
            Label(
                saved ? "Remove from Watchlist" : "Add to Watchlist",
                systemImage: saved ? "bookmark.slash" : "bookmark"
            )
        }
    }
}
