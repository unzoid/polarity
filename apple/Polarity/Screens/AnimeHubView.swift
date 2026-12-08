import PolarKit
import SwiftUI

/// Netflix-grade show-first Anime Hub backed by `PolarClient.animeHome` (batched AniList GraphQL + local Fribb mapping),
/// collapsing Netflix browse header, tall `345:499` portrait `NetflixHeroCard`, seamless top-right `ArtTintWashView`,
/// Airing Today schedule, and single-menu seasonal explorer.
struct AnimeHubView: View {
    enum SeasonalMode: String, CaseIterable, Identifiable {
        case current = "This Season"
        case upcoming = "Next Season"
        case archive = "Archive"

        var id: String { rawValue }
    }

    struct CategoryDestination: Hashable, Identifiable {
        let id: String
        let title: String
        let genre: String
        let tag: String
    }

    @Bindable var model: AppModel
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.motionReduced) private var reduceMotion

    @AppStorage("polarity.prefs.animeTitles") private var animeTitles = "english"
    @AppStorage("polarity.prefs.animeScoreFormat") private var animeScoreFormat = "ten"
    @AppStorage("polarity.prefs.animeCardCountdown") private var animeCardCountdown = true

    @State private var feed: AnimeHomeFeed?
    @State private var todaySchedule: [AnimeCard] = []
    @State private var loading = true
    @State private var errorMessage: String?

    // Collapsing header & layout geometry (matches HomeView 1:1)
    @State private var pageWidth: CGFloat = 393
    @State private var pageHeight: CGFloat = 852
    @State private var topInset: CGFloat = 165
    @State private var headerFill: Double = 0
    @State private var isHeaderCollapsed = false
    @Namespace private var chipGlass

    // Hero carousel + ambient tint + lazy title logos + quick play
    @State private var selectedHeroIndex = 0
    @State private var activeTint: ArtTint?
    @State private var heroLogos: [String: String] = [:]
    @State private var quickPlayingId: String?
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false

    // Navigation & sheets
    @State private var showingSchedule = false
    @State private var showingBrowse = false
    @State private var showingCategoriesSheet = false
    @State private var selectedCategory: CategoryDestination?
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

    /// Exact Netflix `345:499` tall portrait hero card height (matching `HomeView`).
    private var heroHeight: CGFloat {
        let width = min(pageWidth, 560) - 48
        let portrait = (width * 499 / 345).rounded()
        let maxByViewport = (pageHeight * 0.72).rounded()
        return min(max(300, portrait), max(280, maxByViewport))
    }

    private var currentSeasonInfo: (season: AnimeSeasonOption, year: Int) {
        AnimeSeasonOption.current()
    }

    private var nextSeasonInfo: (season: AnimeSeasonOption, year: Int) {
        AnimeSeasonOption.next(from: currentSeasonInfo.season, year: currentSeasonInfo.year)
    }

    /// Prefer crisp vertical 2:3 key art (`posterFallback` textless art or `poster`) for the tall `345:499` portrait `NetflixHeroCard`.
    private var heroItems: [AnimeCard] {
        guard let feed else { return [] }
        let pool = AnimeCatalogHelpers.deduplicated(feed.trending + feed.season)
        let withPoster = pool.filter { $0.posterFallback != nil || $0.poster != nil }
        return Array((withPoster.isEmpty ? pool : withPoster).prefix(6))
    }

    private var currentHeroItem: AnimeCard? {
        let list = heroItems
        guard !list.isEmpty else { return nil }
        return list[min(selectedHeroIndex, list.count - 1)]
    }

    private var heroAutoplayKey: String {
        "\(model.settings.heroAutoplay)|\(reduceMotion)|\(heroItems.count)|\(selectedHeroIndex)|\(drawer?.isPresented == true)|\(showingCategoriesSheet)|\(showingArchiveSheet)|\(quickPlayRequest != nil)"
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

    private func heroArtworkURL(for item: AnimeCard) -> String? {
        // Prefer clean textless AniList portrait key art (or 16:9 fanart) so NetflixHeroCard's
        // PolarTitleLogo never double-logos over a titled poster.
        item.posterFallback ?? item.background ?? item.poster
    }

    private func heroCard(for item: AnimeCard) -> Card {
        let portraitArt = heroArtworkURL(for: item)
        return Card(
            id: item.id,
            kind: item.kind,
            name: AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles),
            poster: portraitArt,
            background: portraitArt,
            logo: resolvedLogo(for: item),
            releaseInfo: item.year.map(String.init),
            rating: AnimeCatalogHelpers.formatScore(item.score, format: animeScoreFormat)
        )
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 20) {
                if let feed {
                    let spotlight = heroItems
                    if !spotlight.isEmpty {
                        animeHeroCarousel(spotlight)
                    }

                    if !todaySchedule.isEmpty {
                        airingTodayShelf
                    }

                    seasonalExplorerSection(feed: feed)

                    let featuredIDs = Set(spotlight.map(\.id))
                    let trendingUnique = feed.trending.filter { !featuredIDs.contains($0.id) }
                    let trendingShelfItems = trendingUnique.count >= 6 ? trendingUnique : feed.trending
                    animePosterShelf(
                        title: "Trending Now",
                        items: AnimeCatalogHelpers.deduplicated(trendingShelfItems),
                        destination: AnimeBrowseView(
                            model: model,
                            initialSort: "TRENDING_DESC",
                            customTitle: "Trending Now"
                        )
                    )

                    if seasonalMode != .upcoming, !feed.upcoming.isEmpty {
                        let nextInfo = nextSeasonInfo
                        animePosterShelf(
                            title: "Coming in \(nextInfo.season.label) \(nextInfo.year)",
                            items: AnimeCatalogHelpers.deduplicated(feed.upcoming),
                            destination: AnimeBrowseView(
                                model: model,
                                initialSeason: nextInfo.season.rawValue,
                                initialYear: nextInfo.year,
                                initialSort: "POPULARITY_DESC",
                                customTitle: "\(nextInfo.season.label) \(nextInfo.year) Anime"
                            )
                        )
                    }

                    animePosterShelf(
                        title: "Highest Rated",
                        items: AnimeCatalogHelpers.deduplicated(feed.top),
                        destination: AnimeBrowseView(
                            model: model,
                            initialSort: "SCORE_DESC",
                            customTitle: "Highest Rated Anime"
                        )
                    )

                    animePosterShelf(
                        title: "Most Popular",
                        items: AnimeCatalogHelpers.deduplicated(feed.popular),
                        destination: AnimeBrowseView(
                            model: model,
                            initialSort: "POPULARITY_DESC",
                            customTitle: "Most Popular Anime"
                        )
                    )

                    animePosterShelf(
                        title: "Anime Movies",
                        items: AnimeCatalogHelpers.deduplicated(feed.movies),
                        destination: AnimeBrowseView(
                            model: model,
                            initialFormat: "MOVIE",
                            initialSort: "POPULARITY_DESC",
                            customTitle: "Anime Movies"
                        )
                    )
                } else if loading {
                    hubLoadingSkeleton
                } else if let errorMessage {
                    PolarErrorState(
                        title: "Couldn't Load Anime Hub",
                        message: errorMessage,
                        icon: "sparkles",
                        onRetry: { Task { await loadHome(force: true) } }
                    )
                    .padding(.top, 40)
                } else {
                    PolarEmptyState(
                        icon: "sparkles",
                        title: "Anime Hub Unavailable",
                        message: "Pull down or tap Reload to fetch seasonal anime.",
                        actionTitle: "Reload",
                        actionIcon: "arrow.clockwise",
                        action: { Task { await loadHome(force: true) } }
                    )
                    .padding(.top, 40)
                }
            }
            .padding(.top, 18)
            .padding(.bottom, PolarSpacing.xl)
            .background(alignment: .top) {
                ArtTintWashView(tint: activeTint, reach: heroHeight + 240, overscroll: 240)
                    .offset(y: -240 - topInset)
            }
        }
        .scrollContentBackground(.hidden)
        .background(PolarColors.canvas.ignoresSafeArea())
        .contentMargins(.top, 106, for: .scrollContent)
        .contentMargins(.top, 52, for: .scrollIndicators)
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size in
            pageWidth = size.width
            pageHeight = size.height
        }
        .modifier(
            BrowseHeaderScrollTracker(
                backdropFill: $headerFill,
                isCollapsed: $isHeaderCollapsed,
                contentTopInset: $topInset
            )
        )
        .overlay(alignment: .top) {
            PolarCollapsingBrowseHeader(
                isCollapsed: isHeaderCollapsed,
                backdropFill: headerFill,
                leading: {
                    PolarWordmark()
                        .frame(height: 36)
                        .accessibilityLabel("Polarity Anime")
                },
                trailing: {
                    BrowseHeaderIconButton(icon: "calendar.badge.clock", label: "Airing Schedule") {
                        showingSchedule = true
                    }
                    Menu {
                        Button {
                            showingBrowse = true
                        } label: {
                            Label("Browse & Filter", systemImage: "line.3.horizontal.decrease.circle")
                        }
                        Button {
                            showingTrackers = true
                        } label: {
                            Label("AniList & MyAnimeList", systemImage: "arrow.triangle.2.circlepath")
                        }
                    } label: {
                        Image(systemName: "ellipsis.circle")
                            .font(.polar(21, weight: .regular))
                            .foregroundStyle(PolarColors.ink)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .accessibilityLabel("More Anime Options")
                },
                pills: {
                    animeHeaderPills
                }
            )
        }
        .toolbar(.hidden, for: .navigationBar)
        .navigationDestination(isPresented: $showingSchedule) {
            AnimeScheduleView(model: model)
        }
        .navigationDestination(isPresented: $showingBrowse) {
            AnimeBrowseView(model: model)
        }
        .navigationDestination(item: $selectedCategory) { dest in
            AnimeBrowseView(
                model: model,
                initialGenre: dest.genre,
                initialTag: dest.tag,
                customTitle: dest.title
            )
        }
        .navigationDestination(isPresented: $showingTrackers) {
            TrackersSettingsView(model: model)
        }
        .sheet(isPresented: $showingCategoriesSheet) {
            animeCategoriesSheet
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .sheet(isPresented: $showingArchiveSheet) {
            archiveSeasonSheet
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
        }
        .refreshable {
            await loadHome(force: true)
            if seasonalMode == .archive {
                await loadArchiveSeason()
            }
        }
        .task(id: "\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)") {
            await loadHome(force: feed != nil)
        }
        .task(id: currentHeroItem?.id) {
            guard let item = currentHeroItem else { return }
            let itemId = item.id
            let artURL = heroArtworkURL(for: item)
            if let extracted = await ArtTintExtractor.shared.tint(for: artURL) {
                guard !Task.isCancelled, currentHeroItem?.id == itemId else { return }
                withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.7)) {
                    activeTint = extracted
                }
            }
        }
        .task(id: heroItems.map(\.id) + todaySchedule.prefix(12).map(\.id)) {
            await resolveArtworkLogos()
        }
        .task(id: "\(seasonalMode.rawValue)|\(archiveSeason.rawValue)|\(archiveYear)|\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)") {
            guard seasonalMode == .archive else { return }
            await loadArchiveSeason()
        }
    }

    // MARK: - Collapsing Header Filter Pills (Schedule · Categories ▾ · Browse All)

    private var animeHeaderPills: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            GlassChipGroup {
                GlassChip(active: false, glass: ("schedule", chipGlass)) {
                    showingSchedule = true
                } label: {
                    Text("Schedule")
                }
                .accessibilityIdentifier("Weekly Schedule")

                GlassChip(active: false, glass: ("categories", chipGlass)) {
                    showingCategoriesSheet = true
                } label: {
                    Text("Categories")
                    Image(systemName: "chevron.down")
                        .font(.polar(11, weight: .bold))
                }

                GlassChip(active: false, glass: ("browse", chipGlass)) {
                    showingBrowse = true
                } label: {
                    Text("Browse All")
                }
                .accessibilityIdentifier("Browse & Filter")
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 4)
        }
        .scrollClipDisabled()
    }

    private var animeCategoriesSheet: some View {
        NavigationStack {
            List {
                Section("Genres") {
                    ForEach(AnimeCatalogHelpers.genres, id: \.self) { genre in
                        Button {
                            showingCategoriesSheet = false
                            selectedCategory = CategoryDestination(
                                id: "genre:\(genre)",
                                title: "\(genre) Anime",
                                genre: genre,
                                tag: ""
                            )
                        } label: {
                            HStack {
                                Text(genre)
                                    .foregroundStyle(PolarColors.ink)
                                Spacer()
                                Image(systemName: "chevron.right")
                                    .font(.polar(.caption, weight: .semibold))
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                        }
                    }
                }
                .polarGroupedRow()

                Section("Themes") {
                    ForEach(AnimeCatalogHelpers.tags, id: \.self) { tag in
                        Button {
                            showingCategoriesSheet = false
                            selectedCategory = CategoryDestination(
                                id: "tag:\(tag)",
                                title: "\(tag) Anime",
                                genre: "",
                                tag: tag
                            )
                        } label: {
                            HStack {
                                Text(tag)
                                    .foregroundStyle(PolarColors.ink)
                                Spacer()
                                Image(systemName: "chevron.right")
                                    .font(.polar(.caption, weight: .semibold))
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                        }
                    }
                }
                .polarGroupedRow()
            }
            .polarGroupedList()
            .navigationTitle("Anime Categories")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { showingCategoriesSheet = false }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    private var archiveSeasonSheet: some View {
        NavigationStack {
            Form {
                Section("Browse Season Archive") {
                    Picker("Season", selection: $archiveSeason) {
                        ForEach(AnimeSeasonOption.allCases) { opt in
                            Text(opt.label).tag(opt)
                        }
                    }
                    Picker("Year", selection: $archiveYear) {
                        ForEach(AnimeCatalogHelpers.archiveYears, id: \.self) { y in
                            Text(String(y)).tag(y)
                        }
                    }
                }
                .polarGroupedRow()
            }
            .polarGroupedList()
            .navigationTitle("Season Archive")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { showingArchiveSheet = false }
                        .foregroundStyle(PolarColors.ink)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Show") {
                        seasonalMode = .archive
                        showingArchiveSheet = false
                    }
                    .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .presentationDetents([.medium])
        .presentationDragIndicator(.visible)
    }

    // MARK: - Tall Portrait Netflix Hero Carousel (Zero Dots)

    private func animeHeroCarousel(_ items: [AnimeCard]) -> some View {
        TabView(selection: $selectedHeroIndex) {
            ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                let card = heroCard(for: item)
                let resumable = model.continueWatching.contains { $0.metaId == item.id }
                NetflixHeroCard(
                    card: card,
                    model: model,
                    anime: item,
                    genreTag: item.genres.first,
                    isResumable: resumable,
                    isQuickPlaying: quickPlayingId == item.id,
                    onQuickPlay: {
                        Task { await quickPlay(item, card: card) }
                    }
                )
                .padding(.horizontal, 24)
                .tag(index)
            }
        }
        .tabViewStyle(.page(indexDisplayMode: .never))
        .frame(height: heroHeight)
        .task(id: heroAutoplayKey) {
            guard model.settings.heroAutoplay,
                  !reduceMotion,
                  items.count > 1,
                  drawer?.isPresented != true,
                  !showingCategoriesSheet,
                  !showingArchiveSheet,
                  quickPlayRequest == nil else {
                return
            }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(8))
                guard !Task.isCancelled, drawer?.isPresented != true else { return }
                withAnimation(.easeInOut(duration: 0.45)) {
                    selectedHeroIndex = (selectedHeroIndex + 1) % items.count
                }
            }
        }
    }

    // MARK: - Airing Today Landscape Shelf (With Title Logo)

    private var airingTodayShelf: some View {
        VStack(alignment: .leading, spacing: 10) {
            shelfHeader(title: "Airing Today", actionTitle: "Schedule") {
                AnimeScheduleView(model: model)
            }

            TimelineView(.periodic(from: .now, by: 60)) { context in
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: 8) {
                        ForEach(todaySchedule.prefix(16), id: \.id) { item in
                            airingTodayCard(item: item, now: context.date)
                        }
                    }
                    .padding(.horizontal, 12)
                }
            }
        }
    }

    private func airingTodayCard(item: AnimeCard, now: Date) -> some View {
        let displayCard = AnimeCatalogHelpers.card(for: item, titlePreference: animeTitles, scoreFormat: animeScoreFormat)
        let titleText = AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles)
        let localTime = item.airingAt.map(AnimeCatalogHelpers.localClockTime) ?? "Today"
        let left = item.airingAt.map { AnimeCatalogHelpers.secondsUntil($0, now: now) }
        let isAired = (left ?? 1) <= 0
        let epText = item.airingEpisode.map { "Ep \($0)" }
        let countdownLabel: String? = item.airingAt.flatMap { airingAt in
            if isAired { return "Aired" }
            return animeCardCountdown ? "in \(AnimeCatalogHelpers.countdownString(until: airingAt, now: now))" : nil
        }
        let subtitle = [epText, localTime, countdownLabel].compactMap { $0 }.joined(separator: " · ")

        let backdropArt = item.background ?? item.posterFallback ?? item.poster

        return TitleDrawerButton(card: displayCard, anime: item, imageURL: backdropArt, cornerRadius: PolarRadii.card) {
            LandscapeCard(
                title: titleText,
                subtitle: subtitle,
                imageURL: backdropArt,
                logoURL: resolvedLogo(for: item),
                rating: AnimeCatalogHelpers.formatScore(item.score, format: animeScoreFormat)
            )
            .frame(width: 244)
        }
        .contextMenu {
            CardContextMenu(card: displayCard, model: model)
        }
        .accessibilityLabel(
            AnimeCatalogHelpers.cardAccessibilityLabel(
                for: item,
                includeAiring: true,
                now: now,
                titlePreference: animeTitles,
                scoreFormat: animeScoreFormat,
                showCountdown: animeCardCountdown
            )
        )
        .accessibilityHint("Opens anime details")
    }

    private func inlineListEmptyNote(_ text: String) -> some View {
        Text(text)
            .font(.polar(.caption))
            .foregroundStyle(PolarColors.inkSecondary)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
    }

    // MARK: - Seasonal Anime Explorer (Single Inline Header Menu)

    private func seasonalExplorerSection(feed: AnimeHomeFeed) -> some View {
        let current = currentSeasonInfo
        let next = nextSeasonInfo
        let activeSeason: (season: AnimeSeasonOption, year: Int) = switch seasonalMode {
        case .current: current
        case .upcoming: next
        case .archive: (archiveSeason, archiveYear)
        }

        let headerTitle = "\(activeSeason.season.label) \(activeSeason.year)"

        let displayedCards: [AnimeCard] = switch seasonalMode {
        case .current: AnimeCatalogHelpers.deduplicated(feed.season)
        case .upcoming: AnimeCatalogHelpers.deduplicated(feed.upcoming)
        case .archive: archiveItems
        }

        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline) {
                Menu {
                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            seasonalMode = .current
                        }
                    } label: {
                        if seasonalMode == .current {
                            Label("This Season (\(current.season.label) \(current.year))", systemImage: "checkmark")
                        } else {
                            Text("This Season (\(current.season.label) \(current.year))")
                        }
                    }

                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            seasonalMode = .upcoming
                        }
                    } label: {
                        if seasonalMode == .upcoming {
                            Label("Next Season (\(next.season.label) \(next.year))", systemImage: "checkmark")
                        } else {
                            Text("Next Season (\(next.season.label) \(next.year))")
                        }
                    }

                    Divider()

                    Button {
                        showingArchiveSheet = true
                    } label: {
                        Label("Browse Archive…", systemImage: "calendar")
                    }
                } label: {
                    HStack(spacing: 5) {
                        Text(headerTitle)
                            .font(.polar(19, weight: .bold))
                            .foregroundStyle(PolarColors.ink)
                        Image(systemName: "chevron.down")
                            .font(.polar(.caption, weight: .bold))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                }
                .accessibilityLabel("Season selector, \(headerTitle)")

                Spacer(minLength: 8)

                NavigationLink(destination: AnimeBrowseView(
                    model: model,
                    initialSeason: activeSeason.season.rawValue,
                    initialYear: activeSeason.year,
                    initialSort: "POPULARITY_DESC",
                    customTitle: "\(activeSeason.season.label) \(activeSeason.year) Anime"
                )) {
                    HStack(spacing: 3) {
                        Text("See All")
                        Image(systemName: "chevron.right")
                            .font(.polar(.caption, weight: .semibold))
                    }
                    .font(.polar(.subheadline, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
                }
            }
            .padding(.horizontal, 12)
            .sensoryFeedback(.selection, trigger: seasonalMode)

            if seasonalMode == .archive && archiveLoading && archiveItems.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(0..<5, id: \.self) { _ in
                            PolarSkeleton(cornerRadius: PolarRadii.poster)
                                .frame(width: cardStyle.posterWidth, height: cardStyle.posterWidth * 1.5)
                        }
                    }
                    .padding(.horizontal, 12)
                }
            } else if seasonalMode == .archive, let archiveError, archiveItems.isEmpty {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Couldn't load \(archiveSeason.label) \(archiveYear)")
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                        Text(archiveError)
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(2)
                    }
                    Spacer()
                    Button("Retry") {
                        Task { await loadArchiveSeason() }
                    }
                    .buttonStyle(PolarGlassButtonStyle())
                }
                .padding(12)
                .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
                .padding(.horizontal, 12)
            } else if displayedCards.isEmpty {
                inlineListEmptyNote("No anime listed for \(activeSeason.season.label) \(activeSeason.year).")
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: 8) {
                        ForEach(displayedCards, id: \.id) { item in
                            animePosterCard(item, showAiring: seasonalMode == .current)
                        }
                    }
                    .padding(.horizontal, 12)
                }
            }
        }
    }

    // MARK: - Shelves (Netflix 12pt margin, 8pt gap, 6pt poster radius, 110pt width)

    private func shelfHeader<Destination: View>(
        title: String,
        actionTitle: String = "See All",
        @ViewBuilder destination: () -> Destination
    ) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(title)
                .font(.polar(19, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .lineLimit(1)
            Spacer(minLength: 8)
            NavigationLink(destination: destination()) {
                HStack(spacing: 3) {
                    Text(actionTitle)
                    Image(systemName: "chevron.right")
                        .font(.polar(.caption, weight: .semibold))
                }
                .font(.polar(.subheadline, weight: .medium))
                .foregroundStyle(PolarColors.inkSecondary)
            }
        }
        .padding(.horizontal, 12)
    }

    @ViewBuilder
    private func animePosterShelf<Destination: View>(
        title: String,
        items: [AnimeCard],
        showAiring: Bool = false,
        destination: Destination
    ) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                shelfHeader(title: title) { destination }

                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: 8) {
                        ForEach(items, id: \.id) { item in
                            animePosterCard(item, showAiring: showAiring)
                        }
                    }
                    .padding(.horizontal, 12)
                }
            }
        }
    }

    private func animePosterCard(_ item: AnimeCard, showAiring: Bool) -> some View {
        let posterW = cardStyle.posterWidth
        let posterH = (posterW * 1.5).rounded()
        let displayCard = AnimeCatalogHelpers.card(for: item, titlePreference: animeTitles, scoreFormat: animeScoreFormat)
        let titleText = AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles)
        let caption = secondaryPosterCaption(for: item, showAiring: showAiring)

        return TitleDrawerButton(card: displayCard, anime: item, imageURL: item.poster ?? item.posterFallback ?? item.background, cornerRadius: PolarRadii.poster) {
            VStack(alignment: .leading, spacing: 6) {
                PosterCard(
                    card: displayCard,
                    isSaved: model.isSaved(item.id),
                    showCaption: false,
                    fallbackPosterURL: item.posterFallback,
                    logoURL: resolvedLogo(for: item),
                    overlayTitleOnTextlessArt: true
                )
                .frame(width: posterW, height: posterH)

                if cardStyle.showTitles || cardStyle.showDetails {
                    VStack(alignment: .leading, spacing: 2) {
                        if cardStyle.showTitles {
                            Text(titleText)
                                .font(.polar(.caption, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                        }
                        if cardStyle.showDetails {
                            Text(caption ?? " ")
                                .font(.polar(.caption2).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                                .opacity(caption == nil ? 0 : 1)
                        }
                    }
                    .frame(width: posterW, alignment: .topLeading)
                }
            }
            .frame(width: posterW, alignment: .topLeading)
        }
        .contextMenu {
            CardContextMenu(card: displayCard, model: model)
        }
        .accessibilityLabel(
            AnimeCatalogHelpers.cardAccessibilityLabel(
                for: item,
                includeAiring: showAiring,
                titlePreference: animeTitles,
                scoreFormat: animeScoreFormat,
                showCountdown: animeCardCountdown
            )
        )
        .accessibilityHint("Opens anime details")
    }

    private func secondaryPosterCaption(for item: AnimeCard, showAiring: Bool) -> String? {
        if showAiring, let ep = item.airingEpisode {
            if animeCardCountdown, let airingAt = item.airingAt, AnimeCatalogHelpers.secondsUntil(airingAt) > 0 {
                return "Ep \(ep) · in \(AnimeCatalogHelpers.countdownString(until: airingAt))"
            }
            return "Ep \(ep)"
        }
        if let label = item.seasonLabel, !label.isEmpty {
            return label
        }
        var parts: [String] = []
        if let year = item.year { parts.append(String(year)) }
        if let fmt = AnimeCatalogHelpers.formatLabel(item.format) { parts.append(fmt) }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    // MARK: - Loading Skeleton

    private var hubLoadingSkeleton: some View {
        VStack(alignment: .leading, spacing: 20) {
            PolarSkeleton(cornerRadius: PolarRadii.hero)
                .frame(height: heroHeight)
                .padding(.horizontal, 24)

            ForEach(0..<3, id: \.self) { _ in
                VStack(alignment: .leading, spacing: 10) {
                    PolarSkeleton(cornerRadius: 6)
                        .frame(width: 170, height: 20)
                        .padding(.horizontal, 12)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(0..<5, id: \.self) { _ in
                                PolarSkeleton(cornerRadius: PolarRadii.poster)
                                    .frame(width: cardStyle.posterWidth, height: cardStyle.posterWidth * 1.5)
                            }
                        }
                        .padding(.horizontal, 12)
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
        let viewing = ViewingLimit.active(for: model)
        if viewing.isRestricted {
            let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
                card,
                anime: item,
                limit: viewing,
                client: model.client,
                allowNetworkRatings: true
            )
            guard allowed else { return }
        }
        if let req = await polarQuickPlayRequest(for: card, model: model) {
            quickPlayRequest = SourceSheetRequest(
                card: req.card,
                videoId: req.videoId,
                subtitle: req.subtitle,
                season: req.season,
                episode: req.episode,
                episodeTitle: req.episodeTitle,
                resumeAt: req.resumeAt,
                runtimeSec: req.runtimeSec,
                episodes: req.episodes,
                isAnime: true,
                autoStart: req.autoStart
            )
        }
    }

    /// Lazily resolves real title logos from `client.meta(kind:id:)` only for Hero spotlight
    /// and Airing Today landscape cards that did not already arrive with an `AnimeCard.logo`.
    private func resolveArtworkLogos() async {
        guard let client = model.client else { return }
        let candidates = AnimeCatalogHelpers.deduplicated(heroItems + Array(todaySchedule.prefix(12)))
            .filter { ($0.logo ?? "").isEmpty && $0.id.hasPrefix("tt") && heroLogos[$0.id] == nil }
        guard !candidates.isEmpty else { return }

        await withTaskGroup(of: (String, String?).self) { group in
            for item in candidates {
                group.addTask {
                    let logo = (try? await client.meta(kind: item.kind, id: item.id))?.card.logo
                    return (item.id, logo)
                }
            }
            for await (id, logo) in group {
                if Task.isCancelled { return }
                heroLogos[id] = logo ?? ""
            }
        }
    }

    private func loadHome(force: Bool) async {
        guard let client = model.client else {
            loading = false
            errorMessage = "Polarity core is unavailable."
            return
        }
        let viewing = ViewingLimit.active(for: model)
        if force || feed == nil { loading = true }
        errorMessage = nil

        let todayKey = AnimeCatalogHelpers.weekdayKey()
        async let todayTask: [AnimeCard] = (try? await client.animeSchedule(day: todayKey)) ?? []

        do {
            let fetchedFeed = try await client.animeHome(includeEvergreen: true)
            let fetchedToday = await todayTask
            guard !Task.isCancelled else { return }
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
            feed = resolvedFeed
            selectedHeroIndex = 0
            todaySchedule = AnimeCatalogHelpers.deduplicated(allowedToday)
        } catch is CancellationError {
            return
        } catch {
            if feed == nil {
                errorMessage = error.localizedDescription
            }
            let fallbackToday = await todayTask
            let allowedToday = await ViewingLimitCertificationResolver.shared.filterAnime(fallbackToday, limit: viewing, client: client)
            if !Task.isCancelled, !allowedToday.isEmpty {
                todaySchedule = AnimeCatalogHelpers.deduplicated(allowedToday)
            }
        }
        loading = false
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
