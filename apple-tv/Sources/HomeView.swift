import PolarKit
import SwiftUI

/// Primary tvOS browse feed supporting Home, Shows, Movies, and Anime tabs.
///
/// Implements Polarity's two-mode Desktop TV browse architecture:
/// - **State A (top of feed):** Framed `1784×708pt` `TVHeroBanner` (visible `1.5pt` border,
///   Liquid Glass `Play` & `More Info`, immediate Frame-0 metadata & Polarity badges) with
///   Row 0's heading and uniform posters peeking cleanly below.
/// - **State B (scrolling into rows):** Pinned full-bleed `536pt` `TVBrowseStage` updating
///   smoothly with the focused card (`140ms` / `240ms` dwell debounce) above dense uniform
///   non-expanding `TVUniformRail` rows (`214×321pt` posters = 7+ visible; `360×202pt` 16:9
///   Continue Watching = 4+ visible) with the next row always visibly peeking.
struct HomeView: View {
    let tab: TVTab

    @EnvironmentObject private var library: Library
    @EnvironmentObject private var router: TVRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var isHeroMode: Bool = true
    @State private var activeRowID: String?
    @State private var stagedItem: TVRailItem?
    @State private var focusHeroToken: Int = 0
    @State private var lastFocusMove: Date = .distantPast
    @State private var pendingStageTask: Task<Void, Never>?

    @State private var menuItem: TVRailItem?
    @State private var menuAnchorRect: CGRect?
    @State private var menuShowRemoveCW: Bool = false

    private static let continueWatchingRailID = "continue-watching"

    init(tab: TVTab = .home) {
        self.tab = tab
    }

    private struct DeduplicatedRow: Identifiable {
        let id: String
        let title: String
        let items: [TVRailItem]
    }

    private var tabRows: [TvRow] {
        library.rows(for: tab)
    }

    private var isLoading: Bool {
        library.isLoading(tab: tab)
    }

    private var heroCard: Card? {
        library.heroCard(for: tab)
    }

    /// Active Continue Watching entries strictly below the profile's watched threshold.
    private var activeContinueWatching: [Resume] {
        guard library.settings.showContinueWatching else { return [] }
        let threshold = library.watchedThresholdFraction
        var seenMetaIDs: Set<String> = []
        var filtered: [Resume] = []
        filtered.reserveCapacity(library.continueWatching.count)

        for resume in library.continueWatching {
            if resume.duration > 0 && resume.progressFraction >= threshold {
                continue
            }
            guard seenMetaIDs.insert(resume.metaId).inserted else { continue }
            filtered.append(resume)
        }
        return filtered
    }

    private var activeResumesByMeta: [String: Resume] {
        var map: [String: Resume] = [:]
        map.reserveCapacity(activeContinueWatching.count)
        for resume in activeContinueWatching {
            map[resume.metaId] = resume
        }
        return map
    }

    private var continueWatchingItems: [TVRailItem] {
        let matching: [Resume]
        switch tab {
        case .home:
            matching = activeContinueWatching
        case .shows:
            matching = activeContinueWatching.filter { $0.kind == "series" }
        case .movies:
            matching = activeContinueWatching.filter { $0.kind == "movie" }
        case .anime, .search, .myPolarity:
            return []
        }

        return matching.map { resume in
            let card = library.resolvedCard(for: resume.asCard)
            return TVRailItem(
                card: card,
                resume: resume,
                kicker: nil,
                badge: nil,
                isAnime: false,
                rowID: Self.continueWatchingRailID,
                rowTitle: L10n.Browse.continueWatching,
                id: "\(tab.rawValue)::\(Self.continueWatchingRailID)::\(resume.videoId)"
            )
        }
    }

    private var deduplicatedRows: [DeduplicatedRow] {
        let resumes = activeResumesByMeta
        var seenRowIDs: Set<String> = []
        var result: [DeduplicatedRow] = []
        result.reserveCapacity(tabRows.count)

        for row in tabRows {
            guard seenRowIDs.insert(row.id).inserted else { continue }
            let items = railItems(for: row, activeResumes: resumes)
            guard !items.isEmpty else { continue }
            result.append(DeduplicatedRow(id: row.id, title: row.title, items: items))
        }
        return result
    }

    private var initialStagedItem: TVRailItem? {
        continueWatchingItems.first ?? deduplicatedRows.first?.items.first
    }

    private var storageNoticeText: String? {
        guard tab == .home, let problem = library.storageProblem, !problem.isEmpty else {
            return nil
        }
        return PolarL10n.format(
            "apple_player.tvStorageProblemNotice",
            defaultValue: "Watch progress couldn't be read (%1$@), so it won't be saved to disk this run.",
            problem
        )
    }

    var body: some View {
        ZStack {
            feedBody
                .focusDisabled(menuItem != nil)

            if let item = menuItem {
                let resolved = library.resolvedCard(for: item.card)
                let resumeCaption = item.resume?.tvHeroResumeCaption
                let subtitle = (resumeCaption?.isEmpty == false) ? resumeCaption : nil

                TVOptionsMenu(
                    title: resolved.name,
                    subtitle: subtitle,
                    actions: TVUniformRail.menuActions(
                        for: item,
                        library: library,
                        showRemoveContinueWatching: menuShowRemoveCW,
                        onPlay: {
                            if menuShowRemoveCW {
                                playContinueItem(item)
                            } else {
                                router.playCard(item.card, resume: item.resume, library: library)
                            }
                        },
                        onOpenDetail: {
                            router.openDetail(resolved, returnFocusID: item.id)
                        }
                    ),
                    anchorRect: menuAnchorRect ?? TVOptionsMenu.expandedRailCardAnchor,
                    onDismiss: dismissOptionsMenu
                )
                .zIndex(30)
                .transition(TVOptionsMenu.transition(reduceMotion: reduceMotion))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onExitCommand(perform: menuItem == nil ? { router.returnToTopNav() } : nil)
        .task(id: tab) {
            await library.loadTab(tab)
        }
        .onAppear {
            library.refreshProgress()
            if stagedItem == nil {
                stagedItem = initialStagedItem
            }
            syncHeroAmbientAndPrefetch(immediate: true)
        }
        .onDisappear {
            pendingStageTask?.cancel()
            pendingStageTask = nil
        }
        .onChange(of: heroCard?.id) { _, _ in
            syncHeroAmbientAndPrefetch(immediate: true)
        }
        .onChange(of: tabRows.first?.id) { _, _ in
            if stagedItem == nil {
                stagedItem = initialStagedItem
            }
            prefetchHeroAndTopRailArtwork()
        }
        .onChange(of: continueWatchingItems.isEmpty) { _, isEmpty in
            if isEmpty && activeRowID == Self.continueWatchingRailID {
                activeRowID = deduplicatedRows.first?.id
            }
        }
        .onChange(of: router.scrollToTopToken) { _, _ in
            pendingStageTask?.cancel()
            pendingStageTask = nil
            if menuItem != nil {
                dismissOptionsMenu()
            }
            if let hero = heroCard {
                library.updateAmbientTint(for: hero)
            }
        }
        .onChange(of: router.isTopNavFocused) { _, focused in
            if focused && menuItem != nil {
                dismissOptionsMenu()
            }
        }
    }

    // MARK: - Feed Content

    @ViewBuilder
    private var feedBody: some View {
        let rows = deduplicatedRows
        let cwItems = continueWatchingItems
        let firstRowID: String? = !cwItems.isEmpty ? Self.continueWatchingRailID : rows.first?.id

        if isLoading && rows.isEmpty && heroCard == nil {
            HomeLoadingSkeleton()
                .onAppear {
                    router.activeFeedPageIsHero = true
                }
        } else if let hero = heroCard {
            TVBrowseFeedContainer(
                hasHero: true,
                stageHeight: TVTheme.stageHeight,
                stagedItem: stagedItem ?? initialStagedItem,
                isHeroMode: $isHeroMode,
                activeRowID: $activeRowID,
                firstRowID: firstRowID,
                scrollToTopToken: router.scrollToTopToken,
                onReturnToHero: {
                    pendingStageTask?.cancel()
                    pendingStageTask = nil
                    focusHeroToken &+= 1
                    library.updateAmbientTint(for: hero)
                }
            ) {
                TVHeroBanner(
                    card: hero,
                    isAnime: tab == .anime,
                    isPageActive: isHeroMode,
                    focusHeroToken: focusHeroToken,
                    storageNotice: storageNoticeText,
                    onPlay: { card in
                        router.playCard(card, library: library)
                    },
                    onOpenDetail: { card in
                        router.openDetail(card, returnFocusID: TVHeroBanner.focusReturnID(for: card.id))
                    },
                    onFocusChanged: { focused in
                        if focused {
                            if !isHeroMode {
                                withAnimation(reduceMotion ? .easeOut(duration: 0.15) : TVTheme.glide) {
                                    isHeroMode = true
                                    activeRowID = nil
                                }
                            }
                            library.updateAmbientTint(for: hero)
                        }
                    }
                )
            } rails: {
                if !cwItems.isEmpty {
                    let rowID = Self.continueWatchingRailID
                    TVUniformRail(
                        title: L10n.Browse.continueWatching,
                        items: cwItems,
                        cardStyle: .landscape,
                        isActiveRow: !isHeroMode && activeRowID == rowID,
                        dimWhenInactive: !isHeroMode,
                        showRemoveContinueWatching: true,
                        onFocusWithin: {
                            enterRailsRow(rowID)
                        },
                        onSelect: { item in
                            playContinueItem(item)
                        },
                        onPlay: { item in
                            playContinueItem(item)
                        },
                        onOpenDetail: { item in
                            router.openDetail(library.resolvedCard(for: item.card), returnFocusID: item.id)
                        },
                        onOpenMenu: { item, rect in
                            openOptionsMenu(for: item, anchorRect: rect, showRemoveContinueWatching: true)
                        },
                        onFocusItem: { item in
                            handleRailItemFocus(item, rowID: rowID)
                        }
                    )
                    .id(rowID)
                }

                ForEach(rows) { row in
                    TVUniformRail(
                        title: row.title,
                        items: row.items,
                        cardStyle: .poster,
                        isActiveRow: !isHeroMode && activeRowID == row.id,
                        dimWhenInactive: !isHeroMode,
                        onFocusWithin: {
                            enterRailsRow(row.id)
                        },
                        onSelect: { item in
                            router.openDetail(library.resolvedCard(for: item.card), returnFocusID: item.id)
                        },
                        onPlay: { item in
                            router.playCard(item.card, resume: item.resume, library: library)
                        },
                        onOpenDetail: { item in
                            router.openDetail(library.resolvedCard(for: item.card), returnFocusID: item.id)
                        },
                        onOpenMenu: { item, rect in
                            openOptionsMenu(for: item, anchorRect: rect, showRemoveContinueWatching: false)
                        },
                        onFocusItem: { item in
                            handleRailItemFocus(item, rowID: row.id)
                        }
                    )
                    .id(row.id)
                }

                if rows.isEmpty {
                    if isLoading {
                        HomeRailSkeleton()
                            .id("loading")
                    } else {
                        feedEmptyState
                            .id("empty")
                    }
                }
            }
        } else {
            VStack(spacing: 0) {
                Spacer(minLength: TVTheme.pageTop)
                feedEmptyState
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .onAppear {
                router.activeFeedPageIsHero = false
            }
        }
    }

    // MARK: - Stage Focus & Dwell Debounce

    private func enterRailsRow(_ rowID: String) {
        if isHeroMode {
            withAnimation(reduceMotion ? .easeOut(duration: 0.15) : TVTheme.glide) {
                isHeroMode = false
                activeRowID = rowID
            }
        } else if activeRowID != rowID {
            activeRowID = rowID
        }
    }

    private func handleRailItemFocus(_ item: TVRailItem, rowID: String) {
        let wasHeroMode = isHeroMode
        enterRailsRow(rowID)
        clearPendingReturnFocusIfSettled()

        let now = Date()
        let isHeld = now.timeIntervalSince(lastFocusMove) < TVTheme.heldThreshold
        lastFocusMove = now

        pendingStageTask?.cancel()

        // First entry from Hero or under Reduce Motion: update stage immediately with zero lag.
        if wasHeroMode || stagedItem == nil || reduceMotion {
            stagedItem = item
            library.updateAmbientTint(for: item.card, immediate: false)
            pendingStageTask = Task {
                await library.enrichCardIfNeeded(item.card)
            }
            return
        }

        let dwell = isHeld ? TVTheme.stageHeldDwell : TVTheme.stageDwell
        pendingStageTask = Task {
            try? await Task.sleep(nanoseconds: dwell)
            guard !Task.isCancelled else { return }
            stagedItem = item
            library.updateAmbientTint(for: item.card, immediate: false)
            await library.enrichCardIfNeeded(item.card)
        }
    }

    // MARK: - Rail Mapping, Playback & Options Menu

    private func playContinueItem(_ item: TVRailItem) {
        if let resume = item.resume {
            router.openPlaying(resume.playing)
        } else {
            router.playCard(item.card, library: library)
        }
    }

    private func openOptionsMenu(for item: TVRailItem, anchorRect: CGRect, showRemoveContinueWatching: Bool) {
        menuShowRemoveCW = showRemoveContinueWatching
        menuAnchorRect = anchorRect
        if reduceMotion {
            menuItem = item
        } else {
            withAnimation(TVTheme.focus) {
                menuItem = item
            }
        }
    }

    private func dismissOptionsMenu() {
        if reduceMotion {
            menuItem = nil
            menuAnchorRect = nil
        } else {
            withAnimation(TVTheme.focus) {
                menuItem = nil
                menuAnchorRect = nil
            }
        }
    }

    private func clearPendingReturnFocusIfSettled() {
        if router.titleStack.isEmpty && router.returnFocusID != nil {
            router.returnFocusID = nil
        }
    }

    private func railItems(for row: TvRow, activeResumes: [String: Resume]) -> [TVRailItem] {
        let isAnimeRow = row.isAnime || tab == .anime
        var seenCardIDs: Set<String> = []
        var items: [TVRailItem] = []
        items.reserveCapacity(row.cards.count)

        for rawCard in row.cards {
            guard seenCardIDs.insert(rawCard.id).inserted else { continue }
            let card = library.resolvedCard(for: rawCard)
            let resume = activeResumes[card.id]

            let kicker: String?
            if isAnimeRow && resume == nil {
                let info = library.cachedInfo(for: card)
                let kickerParts = [info?.seasonLabel, info?.airingLabel]
                    .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
                    .filter { !$0.isEmpty }
                kicker = kickerParts.isEmpty ? nil : kickerParts.joined(separator: " · ")
            } else {
                kicker = nil
            }

            items.append(
                TVRailItem(
                    card: card,
                    resume: resume,
                    kicker: kicker,
                    badge: nil,
                    isAnime: isAnimeRow,
                    rowID: row.id,
                    rowTitle: row.title,
                    id: "\(tab.rawValue)::\(row.id)::\(card.id)"
                )
            )
        }
        return items
    }

    // MARK: - Ambient Tint & Artwork Prefetch

    private func syncHeroAmbientAndPrefetch(immediate: Bool) {
        if let hero = heroCard {
            library.updateAmbientTint(for: hero, immediate: immediate)
        }
        prefetchHeroAndTopRailArtwork()
    }

    private func prefetchHeroAndTopRailArtwork() {
        if let hero = heroCard {
            let resolvedHero = library.resolvedCard(for: hero)
            if let heroArt = resolvedHero.background ?? resolvedHero.poster {
                TVArtworkCache.prefetch(urls: [heroArt], maxPixelSize: 1920)
            }
            if let logo = resolvedHero.logo {
                TVArtworkCache.prefetch(urls: [logo], maxPixelSize: 640)
            }
        }

        var posterURLs: [String] = []
        var backdropURLs: [String] = []

        let cwItems = continueWatchingItems
        if !cwItems.isEmpty {
            for item in cwItems.prefix(6) {
                if let poster = item.card.poster ?? item.card.background {
                    posterURLs.append(poster)
                }
                if let backdrop = item.card.background ?? item.card.poster {
                    backdropURLs.append(backdrop)
                }
            }
        } else if let firstRow = tabRows.first {
            for raw in firstRow.cards.prefix(8) {
                let card = library.resolvedCard(for: raw)
                if let poster = card.poster ?? card.background {
                    posterURLs.append(poster)
                }
                if let backdrop = card.background ?? card.poster {
                    backdropURLs.append(backdrop)
                }
            }
        }

        if let nextRow = (!cwItems.isEmpty ? tabRows.first : tabRows.dropFirst().first) {
            for raw in nextRow.cards.prefix(6) {
                let card = library.resolvedCard(for: raw)
                if let poster = card.poster ?? card.background {
                    posterURLs.append(poster)
                }
            }
        }

        if !posterURLs.isEmpty {
            TVArtworkCache.prefetch(urls: posterURLs, maxPixelSize: 480)
        }
        if !backdropURLs.isEmpty {
            TVArtworkCache.prefetch(urls: Array(backdropURLs.prefix(4)), maxPixelSize: 1280)
        }
    }

    // MARK: - Empty / Error States

    @ViewBuilder
    private var feedEmptyState: some View {
        if tab == .anime {
            TVEmptyStateView(
                title: L10n.Anime.loadErrorTitle,
                message: library.animeError ?? L10n.Anime.loadErrorNow,
                actionTitle: L10n.Anime.tryAgain
            ) {
                Task { await library.reloadTab(.anime) }
            }
        } else {
            let message = tab == .home
                ? PolarL10n.string(
                    "apple_player.tvHomeLoadFailed",
                    defaultValue: "Home's rows couldn't be loaded. Check the Apple TV's network connection."
                )
                : L10n.Browse.catalogLoadFailed
            TVEmptyStateView(
                title: PolarL10n.string("apple_player.tvNothingToShow", defaultValue: "Nothing to show yet"),
                message: message,
                actionTitle: PolarL10n.string("apple_player.tryAgain", defaultValue: "Try Again")
            ) {
                Task { await library.reloadTab(tab) }
            }
        }
    }
}

// MARK: - Cinema Loading Skeleton

/// Netflix-style placeholder (shared `PolarSkeleton` pulse, sharp corners, reading-order stagger) matching
/// the iOS `BrowseHeroSkeleton`: logo, meta and button blocks where the Hero's copy lands, then a poster row.
private struct HomeLoadingSkeleton: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            heroSkeleton
            HomeRailSkeleton(staggerOffset: 3)
        }
        .padding(.top, TVTheme.pageTop)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L10n.Browse.loading)
    }

    private var heroSkeleton: some View {
        ZStack(alignment: .bottomLeading) {
            Color.clear
            VStack(alignment: .leading, spacing: 18) {
                PolarSkeleton(cornerRadius: 0, staggerIndex: 0)
                    .frame(width: 460, height: 150)
                PolarSkeleton(cornerRadius: 0, staggerIndex: 1)
                    .frame(width: 380, height: 26)
                PolarSkeleton(cornerRadius: 0, staggerIndex: 1)
                    .frame(width: 620, height: 44)
                HStack(spacing: 16) {
                    PolarSkeleton(cornerRadius: 0, staggerIndex: 2)
                        .frame(width: 200, height: 60)
                    PolarSkeleton(cornerRadius: 0, staggerIndex: 2)
                        .frame(width: 200, height: 60)
                }
                .padding(.top, 10)
            }
            .padding(.leading, 64)
            .padding(.bottom, 52)
        }
        .frame(width: TVTheme.heroSize.width, height: TVTheme.heroSize.height)
        .padding(.horizontal, TVTheme.inset)
    }
}

/// Uniform 7+ poster placeholder row matching `TVUniformRail` geometry.
private struct HomeRailSkeleton: View {
    var staggerOffset = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            PolarSkeleton(cornerRadius: 0, staggerIndex: staggerOffset)
                .frame(width: 220, height: 24)
                .padding(.horizontal, TVTheme.inset)

            HStack(spacing: TVTheme.cardGap) {
                ForEach(0..<8, id: \.self) { index in
                    PolarSkeleton(cornerRadius: 0, staggerIndex: staggerOffset + 1 + index)
                        .frame(width: TVTheme.posterWidth, height: TVTheme.posterHeight)
                }
            }
            .padding(.horizontal, TVTheme.inset)
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .accessibilityHidden(true)
    }
}
