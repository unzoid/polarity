import PolarKit
import SwiftUI

/// Personal living-room Library hub consolidating Continue Watching, My List, Playlists, and
/// Recently Watched history in Desktop TV Mode Stage + Dense Uniform Rails layout.
///
/// The top navigation tab (`Library`) already names the screen, so no page eyebrow, display
/// title, stat pills, or section header counts appear. Uses a pinned `500pt` `TVBrowseStage`
/// above uniform non-expanding shelves (`360×202pt` Continue Watching & Playlists, `214×321pt`
/// My List & Recently Watched).
struct MyPolarityView: View {
    @EnvironmentObject private var library: Library
    @EnvironmentObject private var router: TVRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.tvSelectTab) private var selectTab

    @State private var activeRowID: String?
    @State private var stagedItem: TVRailItem?
    @State private var lastFocusMove: Date = .distantPast
    @State private var pendingStageTask: Task<Void, Never>?

    @State private var activeOptionsMenu: ActiveOptionsMenu?
    @State private var showingNewPlaylistPanel: Bool = false
    @State private var newPlaylistName: String = ""

    private enum SectionID {
        static let continueWatching = "library/continue-watching"
        static let myList = "library/my-list"
        static let playlists = "library/playlists"
        static let recentlyWatched = "library/recently-watched"
    }

    private enum ActiveOptionsMenu {
        case railItem(item: TVRailItem, anchorRect: CGRect?, showRemoveContinueWatching: Bool)
        case playlist(playlist: PlaylistRecord, anchorRect: CGRect?)
    }

    /// Active Continue Watching entries strictly below the profile's watched threshold.
    private var activeContinueWatching: [Resume] {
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
        activeContinueWatching.map { resume in
            let card = library.resolvedCard(for: resume.asCard)
            return TVRailItem(
                card: card,
                resume: resume,
                kicker: nil,
                badge: nil,
                isAnime: false,
                rowID: SectionID.continueWatching,
                rowTitle: L10n.Browse.continueWatching,
                id: "\(SectionID.continueWatching)::\(resume.videoId)"
            )
        }
    }

    private var myListItems: [TVRailItem] {
        let resumes = activeResumesByMeta
        var seenIDs: Set<String> = []
        var items: [TVRailItem] = []
        items.reserveCapacity(library.savedLibrary.count)

        for saved in library.savedLibrary {
            guard seenIDs.insert(saved.id).inserted else { continue }
            let card = library.resolvedCard(for: saved.asCard)
            let resume = resumes[card.id]
            items.append(
                TVRailItem(
                    card: card,
                    resume: resume,
                    kicker: nil,
                    badge: nil,
                    isAnime: false,
                    rowID: SectionID.myList,
                    rowTitle: L10n.Library.myList,
                    id: "\(SectionID.myList)::\(card.id)"
                )
            )
        }
        return items
    }

    private var recentlyWatchedItems: [TVRailItem] {
        let threshold = library.watchedThresholdFraction
        var seenMetaIDs: Set<String> = []
        var items: [TVRailItem] = []
        items.reserveCapacity(library.watchHistory.count)

        for entry in library.watchHistory {
            guard seenMetaIDs.insert(entry.metaId).inserted else { continue }
            let card = library.resolvedCard(for: entry.asCard)
            let finished = entry.duration > 0 && entry.progressFraction >= threshold

            let kicker: String?
            if finished, let season = entry.season, let episode = entry.episode {
                kicker = "S\(season) · E\(episode)"
            } else {
                kicker = nil
            }

            items.append(
                TVRailItem(
                    card: card,
                    resume: finished ? nil : entry,
                    kicker: kicker,
                    badge: nil,
                    isAnime: false,
                    rowID: SectionID.recentlyWatched,
                    rowTitle: L10n.Library.recentlyWatched,
                    id: "\(SectionID.recentlyWatched)::\(entry.metaId)"
                )
            )
        }
        return items
    }

    private var availableSectionIDs: [String] {
        var ids: [String] = []
        if !continueWatchingItems.isEmpty {
            ids.append(SectionID.continueWatching)
        }
        if !myListItems.isEmpty {
            ids.append(SectionID.myList)
        }
        if !library.playlists.isEmpty {
            ids.append(SectionID.playlists)
        }
        if !recentlyWatchedItems.isEmpty {
            ids.append(SectionID.recentlyWatched)
        }
        return ids
    }

    private var firstRowID: String? {
        availableSectionIDs.first
    }

    private var initialStagedItem: TVRailItem? {
        if let first = continueWatchingItems.first { return first }
        if let first = myListItems.first { return first }
        if let playlist = library.playlists.first, let entry = playlist.items.first {
            return TVRailItem(
                card: library.resolvedCard(for: entry.asCard),
                kicker: playlist.name,
                rowID: SectionID.playlists,
                rowTitle: L10n.Library.playlists,
                id: "\(SectionID.playlists)::\(playlist.id)::\(entry.id)"
            )
        }
        return recentlyWatchedItems.first
    }

    private var isCompletelyEmpty: Bool {
        availableSectionIDs.isEmpty
    }

    private var hasOverlay: Bool {
        activeOptionsMenu != nil || showingNewPlaylistPanel
    }

    var body: some View {
        ZStack {
            hubContent
                .tvPanelBackdrop(isPresented: showingNewPlaylistPanel, reduceMotion: reduceMotion)
                .focusDisabled(hasOverlay)

            if let menu = activeOptionsMenu {
                optionsMenuOverlay(for: menu)
                    .zIndex(30)
                    .transition(TVOptionsMenu.transition(reduceMotion: reduceMotion))
            }

            if showingNewPlaylistPanel {
                TVNewPlaylistPanel(
                    name: $newPlaylistName,
                    onCreate: submitNewPlaylist,
                    onCancel: closeNewPlaylistPanel
                )
                .zIndex(35)
                .transition(TVPanel<EmptyView>.transition(reduceMotion: reduceMotion))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onExitCommand(perform: hasOverlay ? nil : { router.returnToTopNav() })
        .onAppear {
            router.activeFeedPageIsHero = false
            library.refreshLocalState()
            reconcileActiveRow()
            if stagedItem == nil {
                stagedItem = initialStagedItem
            }
            seedAmbientTint(immediate: true)
            prefetchTopPosters()
            if let seed = stagedItem ?? initialStagedItem {
                Task { await library.enrichCardIfNeeded(seed.card) }
            }
        }
        .onDisappear {
            pendingStageTask?.cancel()
            pendingStageTask = nil
        }
        .onChange(of: availableSectionIDs) { _, _ in
            reconcileActiveRow()
            if stagedItem == nil {
                stagedItem = initialStagedItem
            }
        }
        .onChange(of: router.scrollToTopToken) { _, _ in
            pendingStageTask?.cancel()
            pendingStageTask = nil
            dismissOverlays()
            seedAmbientTint(immediate: false)
        }
        .onChange(of: router.isTopNavFocused) { _, focused in
            if focused && hasOverlay {
                dismissOverlays()
            }
        }
    }

    // MARK: - Feed & Empty State

    @ViewBuilder
    private var hubContent: some View {
        let cwItems = continueWatchingItems
        let savedItems = myListItems
        let historyItems = recentlyWatchedItems

        if isCompletelyEmpty {
            VStack(spacing: 0) {
                Spacer().frame(height: 200)
                TVEmptyStateView(
                    showBrandMark: true,
                    title: L10n.Library.emptyTitle,
                    message: L10n.Library.phoneEmptyBody,
                    actionTitle: L10n.AppleLibrary.browseHome
                ) {
                    selectTab(.home)
                }
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            TVBrowseFeedContainer(
                stageHeight: 500,
                stagedItem: stagedItem ?? initialStagedItem,
                activeRowID: $activeRowID,
                firstRowID: firstRowID,
                scrollToTopToken: router.scrollToTopToken
            ) {
                if !cwItems.isEmpty {
                    let rowID = SectionID.continueWatching
                    TVUniformRail(
                        title: L10n.Browse.continueWatching,
                        items: cwItems,
                        cardStyle: .landscape,
                        isActiveRow: (activeRowID ?? firstRowID) == rowID,
                        dimWhenInactive: true,
                        showRemoveContinueWatching: true,
                        onFocusWithin: {
                            activeRowID = rowID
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
                            openRailOptionsMenu(for: item, anchorRect: rect, showRemoveContinueWatching: true)
                        },
                        onFocusItem: { item in
                            handleItemFocus(item, rowID: rowID)
                        }
                    )
                    .id(rowID)
                }

                if !savedItems.isEmpty {
                    let rowID = SectionID.myList
                    TVUniformRail(
                        title: L10n.Library.myList,
                        items: savedItems,
                        cardStyle: .poster,
                        isActiveRow: (activeRowID ?? firstRowID) == rowID,
                        dimWhenInactive: true,
                        onFocusWithin: {
                            activeRowID = rowID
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
                            openRailOptionsMenu(for: item, anchorRect: rect, showRemoveContinueWatching: false)
                        },
                        onFocusItem: { item in
                            handleItemFocus(item, rowID: rowID)
                        }
                    )
                    .id(rowID)
                }

                if !library.playlists.isEmpty {
                    let rowID = SectionID.playlists
                    TVPlaylistsShelf(
                        playlists: library.playlists,
                        isActiveRow: (activeRowID ?? firstRowID) == rowID,
                        onFocusWithin: {
                            activeRowID = rowID
                        },
                        onFocusPlaylist: { playlist in
                            handlePlaylistFocus(playlist, rowID: rowID)
                        },
                        onOpenPlaylist: { playlist in
                            router.openPlaylist(playlist)
                        },
                        onPlayFirst: { playlist in
                            playFirstItem(in: playlist)
                        },
                        onOpenMenu: { playlist, anchorRect in
                            openPlaylistOptionsMenu(for: playlist, anchorRect: anchorRect)
                        },
                        onCreatePlaylist: {
                            openNewPlaylistPanel()
                        }
                    )
                    .id(rowID)
                }

                if !historyItems.isEmpty {
                    let rowID = SectionID.recentlyWatched
                    TVUniformRail(
                        title: L10n.Library.recentlyWatched,
                        items: historyItems,
                        cardStyle: .poster,
                        isActiveRow: (activeRowID ?? firstRowID) == rowID,
                        dimWhenInactive: true,
                        onFocusWithin: {
                            activeRowID = rowID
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
                            openRailOptionsMenu(for: item, anchorRect: rect, showRemoveContinueWatching: false)
                        },
                        onFocusItem: { item in
                            handleItemFocus(item, rowID: rowID)
                        }
                    )
                    .id(rowID)
                }
            }
        }
    }

    // MARK: - Stage Focus & Dwell Debounce

    private func handleItemFocus(_ item: TVRailItem, rowID: String) {
        activeRowID = rowID
        clearPendingReturnFocusIfSettled()
        scheduleStageUpdate(for: item)
    }

    private func handlePlaylistFocus(_ playlist: PlaylistRecord, rowID: String) {
        activeRowID = rowID
        guard let first = playlist.items.first else { return }
        let card = library.resolvedCard(for: first.asCard)
        let staged = TVRailItem(
            card: card,
            kicker: "\(playlist.name) · \(L10n.Library.itemCount(count: playlist.items.count))",
            rowID: SectionID.playlists,
            rowTitle: L10n.Library.playlists,
            id: "\(SectionID.playlists)::\(playlist.id)::\(first.id)"
        )
        scheduleStageUpdate(for: staged)
    }

    private func scheduleStageUpdate(for item: TVRailItem) {
        let now = Date()
        let isHeld = now.timeIntervalSince(lastFocusMove) < TVTheme.heldThreshold
        lastFocusMove = now

        pendingStageTask?.cancel()

        if stagedItem == nil || reduceMotion {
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

    // MARK: - Options Menu Overlay

    @ViewBuilder
    private func optionsMenuOverlay(for menu: ActiveOptionsMenu) -> some View {
        switch menu {
        case let .railItem(item, anchorRect, showRemoveContinueWatching):
            let resolved = library.resolvedCard(for: item.card)
            let resumeCaption = item.resume?.tvHeroResumeCaption
            let subtitle = (resumeCaption?.isEmpty == false) ? resumeCaption : nil

            TVOptionsMenu(
                title: resolved.name,
                subtitle: subtitle,
                actions: TVUniformRail.menuActions(
                    for: item,
                    library: library,
                    showRemoveContinueWatching: showRemoveContinueWatching,
                    onPlay: {
                        if showRemoveContinueWatching {
                            playContinueItem(item)
                        } else {
                            router.playCard(item.card, resume: item.resume, library: library)
                        }
                    },
                    onOpenDetail: {
                        router.openDetail(resolved, returnFocusID: item.id)
                    }
                ),
                anchorRect: anchorRect ?? TVOptionsMenu.expandedRailCardAnchor,
                onDismiss: dismissOptionsMenu
            )

        case let .playlist(playlist, anchorRect):
            TVOptionsMenu(
                title: playlist.name,
                subtitle: L10n.Library.itemCount(count: playlist.items.count),
                actions: playlistMenuActions(for: playlist),
                anchorRect: anchorRect ?? CGRect(x: TVTheme.inset, y: 540, width: 360, height: 202),
                onDismiss: dismissOptionsMenu
            )
        }
    }

    private func playlistMenuActions(for playlist: PlaylistRecord) -> [TVMenuAction] {
        var actions: [TVMenuAction] = [
            TVMenuAction(
                id: "open-playlist",
                title: PolarL10n.string("apple_player.tvOpenPlaylist", defaultValue: "Open Playlist"),
                icon: "rectangle.stack",
                action: {
                    router.openPlaylist(playlist)
                }
            ),
        ]

        if !playlist.items.isEmpty {
            actions.append(
                TVMenuAction(
                    id: "play-playlist",
                    title: L10n.Detail.play,
                    icon: "play.fill",
                    action: {
                        playFirstItem(in: playlist)
                    }
                )
            )
        }

        actions.append(
            TVMenuAction(
                id: "delete-playlist",
                title: L10n.AppleLibrary.deletePlaylist,
                icon: "trash",
                isDestructive: true,
                action: {
                    _ = library.deletePlaylist(id: playlist.id)
                }
            )
        )

        return actions
    }

    // MARK: - Actions & State Helpers

    private func reconcileActiveRow() {
        router.activeFeedPageIsHero = false
        guard let first = availableSectionIDs.first else {
            activeRowID = nil
            return
        }
        if let activeRowID, availableSectionIDs.contains(activeRowID) {
            return
        }
        activeRowID = first
    }

    private func playContinueItem(_ item: TVRailItem) {
        if let resume = item.resume {
            router.openPlaying(resume.playing)
        } else {
            router.playCard(item.card, library: library)
        }
    }

    private func playFirstItem(in playlist: PlaylistRecord) {
        guard let first = playlist.items.first else {
            router.openPlaylist(playlist)
            return
        }
        router.playCard(first.asCard, library: library)
    }

    private func openRailOptionsMenu(for item: TVRailItem, anchorRect: CGRect, showRemoveContinueWatching: Bool) {
        if reduceMotion {
            activeOptionsMenu = .railItem(
                item: item,
                anchorRect: anchorRect,
                showRemoveContinueWatching: showRemoveContinueWatching
            )
        } else {
            withAnimation(TVTheme.focus) {
                activeOptionsMenu = .railItem(
                    item: item,
                    anchorRect: anchorRect,
                    showRemoveContinueWatching: showRemoveContinueWatching
                )
            }
        }
    }

    private func openPlaylistOptionsMenu(for playlist: PlaylistRecord, anchorRect: CGRect) {
        if reduceMotion {
            activeOptionsMenu = .playlist(playlist: playlist, anchorRect: anchorRect)
        } else {
            withAnimation(TVTheme.focus) {
                activeOptionsMenu = .playlist(playlist: playlist, anchorRect: anchorRect)
            }
        }
    }

    private func dismissOptionsMenu() {
        if reduceMotion {
            activeOptionsMenu = nil
        } else {
            withAnimation(TVTheme.focus) {
                activeOptionsMenu = nil
            }
        }
    }

    private func openNewPlaylistPanel() {
        newPlaylistName = ""
        activeOptionsMenu = nil
        if reduceMotion {
            showingNewPlaylistPanel = true
        } else {
            withAnimation(TVTheme.panelIn) {
                showingNewPlaylistPanel = true
            }
        }
    }

    private func closeNewPlaylistPanel() {
        if reduceMotion {
            showingNewPlaylistPanel = false
        } else {
            withAnimation(TVTheme.panelOut) {
                showingNewPlaylistPanel = false
            }
        }
    }

    private func submitNewPlaylist() {
        let trimmed = newPlaylistName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        _ = library.createPlaylist(name: trimmed)
        closeNewPlaylistPanel()
    }

    private func dismissOverlays() {
        if activeOptionsMenu != nil {
            dismissOptionsMenu()
        }
        if showingNewPlaylistPanel {
            closeNewPlaylistPanel()
        }
    }

    private func clearPendingReturnFocusIfSettled() {
        if router.titleStack.isEmpty && router.returnFocusID != nil {
            router.returnFocusID = nil
        }
    }

    private func seedAmbientTint(immediate: Bool) {
        let seed: Card? = activeContinueWatching.first?.asCard
            ?? library.savedLibrary.first?.asCard
            ?? library.playlists.first?.items.first?.asCard
            ?? library.watchHistory.first?.asCard
        if let seed {
            library.updateAmbientTint(for: seed, immediate: immediate)
        }
    }

    private func prefetchTopPosters() {
        var posterURLs: [String] = []
        posterURLs.append(contentsOf: activeContinueWatching.prefix(5).compactMap { $0.poster ?? $0.background })
        posterURLs.append(contentsOf: library.savedLibrary.prefix(7).compactMap(\.poster))
        if !posterURLs.isEmpty {
            TVArtworkCache.prefetch(urls: posterURLs, maxPixelSize: 480)
        }

        let backdropURLs = activeContinueWatching.prefix(4).compactMap { $0.background ?? $0.poster }
        if !backdropURLs.isEmpty {
            TVArtworkCache.prefetch(urls: backdropURLs, maxPixelSize: 1280)
        }
    }
}

// MARK: - Playlists Shelf (Uniform 360×202 2×2 Mosaic Tiles)

private struct TVPlaylistsShelf: View {
    let playlists: [PlaylistRecord]
    let isActiveRow: Bool
    let onFocusWithin: () -> Void
    let onFocusPlaylist: (PlaylistRecord) -> Void
    let onOpenPlaylist: (PlaylistRecord) -> Void
    let onPlayFirst: (PlaylistRecord) -> Void
    let onOpenMenu: (PlaylistRecord, CGRect) -> Void
    let onCreatePlaylist: () -> Void

    @EnvironmentObject private var library: Library
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @FocusState private var focusedTileID: String?
    @State private var rememberedTileID: String?
    @Namespace private var shelfScope

    private static let newPlaylistTileID = "__new-playlist__"

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            TVSectionHeader(title: L10n.Library.playlists, isActive: isActiveRow)
                .frame(height: 30, alignment: .leading)
                .padding(.horizontal, TVTheme.inset)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: TVTheme.cardGap) {
                    ForEach(playlists, id: \.id) { playlist in
                        let isPreferred = (rememberedTileID ?? playlists.first?.id) == playlist.id
                        TVPlaylistMosaicTile(
                            playlist: playlist,
                            posterURLs: posterURLs(for: playlist),
                            isFocused: focusedTileID == playlist.id,
                            onOpen: { onOpenPlaylist(playlist) },
                            onPlayFirst: { onPlayFirst(playlist) },
                            onOpenMenu: { rect in onOpenMenu(playlist, rect) }
                        )
                        .focused($focusedTileID, equals: playlist.id)
                        .prefersDefaultFocus(isPreferred, in: shelfScope)
                        .id(playlist.id)
                    }

                    TVNewPlaylistTile(
                        isFocused: focusedTileID == Self.newPlaylistTileID,
                        onCreate: onCreatePlaylist
                    )
                    .focused($focusedTileID, equals: Self.newPlaylistTileID)
                    .prefersDefaultFocus(
                        rememberedTileID == Self.newPlaylistTileID || playlists.isEmpty,
                        in: shelfScope
                    )
                    .id(Self.newPlaylistTileID)
                }
                .padding(.horizontal, TVTheme.inset)
                .padding(.vertical, 18)
            }
            .scrollClipDisabled()
            .focusSection()
            .focusScope(shelfScope)
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .opacity(isActiveRow ? 1.0 : 0.54)
        .animation(reduceMotion ? nil : TVTheme.focus, value: isActiveRow)
        .onChange(of: focusedTileID) { _, new in
            guard let new else { return }
            rememberedTileID = new
            onFocusWithin()
            if let playlist = playlists.first(where: { $0.id == new }) {
                onFocusPlaylist(playlist)
            }
        }
    }

    private func posterURLs(for playlist: PlaylistRecord) -> [String] {
        var urls: [String] = []
        var seen: Set<String> = []
        for entry in playlist.items {
            let resolved = library.resolvedCard(for: entry.asCard)
            if let poster = resolved.poster ?? entry.poster,
               !poster.isEmpty,
               seen.insert(poster).inserted {
                urls.append(poster)
                if urls.count == 4 { break }
            }
        }
        return urls
    }
}

/// Borderless `360×202` radius-12 2×2 cover mosaic playlist tile matching Continue Watching card scale,
/// with external focus ring on artwork only (`TVArtworkButtonStyle`) and generous 18pt caption gap.
private struct TVPlaylistMosaicTile: View {
    let playlist: PlaylistRecord
    let posterURLs: [String]
    let isFocused: Bool
    let onOpen: () -> Void
    let onPlayFirst: () -> Void
    let onOpenMenu: (CGRect) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var suppressSelectUntil: Date = .distantPast
    @State private var tileFrame: CGRect = CGRect(x: TVTheme.inset, y: 540, width: 360, height: 202)

    private static let tileWidth: CGFloat = TVTheme.landscapeCardSize.width
    private static let tileHeight: CGFloat = TVTheme.landscapeCardSize.height
    private static let cornerRadius: CGFloat = TVTheme.cardRadius
    private static let gridGap: CGFloat = 2
    private static let cellWidth: CGFloat = (tileWidth - gridGap) / 2
    private static let cellHeight: CGFloat = (tileHeight - gridGap) / 2

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Self.cornerRadius, style: .continuous)

        VStack(alignment: .leading, spacing: 18) {
            Button {
                guard Date() >= suppressSelectUntil else { return }
                onOpen()
            } label: {
                mosaicArtwork
                    .frame(width: Self.tileWidth, height: Self.tileHeight)
                    .clipShape(shape)
            }
            .buttonStyle(TVArtworkButtonStyle(cornerRadius: Self.cornerRadius, lift: 1.05))
            .background(
                GeometryReader { proxy in
                    let frame = proxy.frame(in: .global)
                    Color.clear
                        .onAppear {
                            if frame.width > 0 && frame.height > 0 {
                                tileFrame = frame
                            }
                        }
                        .onChange(of: frame) { _, next in
                            if next.width > 0 && next.height > 0 {
                                tileFrame = next
                            }
                        }
                }
            )
            .onPlayPauseCommand {
                if !playlist.items.isEmpty {
                    onPlayFirst()
                } else {
                    onOpen()
                }
            }
            .simultaneousGesture(
                LongPressGesture(minimumDuration: 0.5)
                    .onEnded { _ in
                        suppressSelectUntil = Date().addingTimeInterval(0.35)
                        onOpenMenu(tileFrame)
                    }
            )
            .accessibilityLabel("\(playlist.name), \(L10n.Library.itemCount(count: playlist.items.count))")

            VStack(alignment: .leading, spacing: 4) {
                Text(playlist.name)
                    .font(.polar(20, weight: .semibold, relativeTo: .headline))
                    .foregroundStyle(isFocused ? TVTheme.ink : TVTheme.ink2)
                    .lineLimit(1)
                    .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)

                Text(L10n.Library.itemCount(count: playlist.items.count))
                    .font(.polar(17, weight: .regular, relativeTo: .caption))
                    .foregroundStyle(TVTheme.ink3)
                    .lineLimit(1)
            }
            .frame(width: Self.tileWidth, alignment: .leading)
            .accessibilityHidden(true)
        }
        .zIndex(isFocused ? 5 : 0)
    }

    @ViewBuilder
    private var mosaicArtwork: some View {
        if posterURLs.isEmpty {
            ZStack {
                VStack(spacing: Self.gridGap) {
                    HStack(spacing: Self.gridGap) {
                        TVTheme.fillRest.frame(width: Self.cellWidth, height: Self.cellHeight)
                        TVTheme.fillRest.frame(width: Self.cellWidth, height: Self.cellHeight)
                    }
                    HStack(spacing: Self.gridGap) {
                        TVTheme.fillRest.frame(width: Self.cellWidth, height: Self.cellHeight)
                        TVTheme.fillRest.frame(width: Self.cellWidth, height: Self.cellHeight)
                    }
                }
                Image(systemName: "rectangle.stack")
                    .font(.system(size: 34, weight: .light))
                    .foregroundStyle(TVTheme.ink3)
            }
        } else if posterURLs.count == 1 {
            TVArtworkImage(
                url: posterURLs[0],
                label: playlist.name,
                maxPixelSize: 640,
                contentMode: .fill
            )
            .frame(width: Self.tileWidth, height: Self.tileHeight)
            .clipped()
        } else {
            VStack(spacing: Self.gridGap) {
                HStack(spacing: Self.gridGap) {
                    mosaicCell(at: 0)
                    mosaicCell(at: 1)
                }
                HStack(spacing: Self.gridGap) {
                    mosaicCell(at: 2)
                    mosaicCell(at: 3)
                }
            }
            .frame(width: Self.tileWidth, height: Self.tileHeight)
        }
    }

    @ViewBuilder
    private func mosaicCell(at index: Int) -> some View {
        if posterURLs.indices.contains(index) {
            TVArtworkImage(
                url: posterURLs[index],
                label: "",
                maxPixelSize: 360,
                contentMode: .fill
            )
            .frame(width: Self.cellWidth, height: Self.cellHeight)
            .clipped()
        } else {
            TVTheme.fillRest
                .frame(width: Self.cellWidth, height: Self.cellHeight)
        }
    }
}

/// Borderless `360×202` `New Playlist` tile opening the full-screen `TVNewPlaylistPanel`.
private struct TVNewPlaylistTile: View {
    let isFocused: Bool
    let onCreate: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let tileWidth: CGFloat = TVTheme.landscapeCardSize.width
    private static let tileHeight: CGFloat = TVTheme.landscapeCardSize.height
    private static let cornerRadius: CGFloat = TVTheme.cardRadius

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Self.cornerRadius, style: .continuous)
        let title = PolarL10n.string("apple_player.tvNewPlaylist", defaultValue: "New Playlist")

        VStack(alignment: .leading, spacing: 18) {
            Button(action: onCreate) {
                ZStack {
                    TVTheme.fillRest
                    Image(systemName: "plus")
                        .font(.system(size: 36, weight: .light))
                        .foregroundStyle(isFocused ? TVTheme.ink : TVTheme.ink3)
                        .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                }
                .frame(width: Self.tileWidth, height: Self.tileHeight)
                .clipShape(shape)
            }
            .buttonStyle(TVArtworkButtonStyle(cornerRadius: Self.cornerRadius, lift: 1.05))
            .accessibilityLabel(title)

            VStack(alignment: .leading, spacing: 4) {
                Text(title)
                    .font(.polar(20, weight: .semibold, relativeTo: .headline))
                    .foregroundStyle(isFocused ? TVTheme.ink : TVTheme.ink2)
                    .lineLimit(1)
                    .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)

                Text(" ")
                    .font(.polar(17, weight: .regular, relativeTo: .caption))
                    .hidden()
            }
            .frame(width: Self.tileWidth, alignment: .leading)
            .accessibilityHidden(true)
        }
        .zIndex(isFocused ? 5 : 0)
    }
}

// MARK: - New Playlist Name Creator Panel (`TVPanel` + `TVKeyboard`)

/// Full-screen borderless playlist creator panel using `TVSearchField` + `TVKeyboard`.
private struct TVNewPlaylistPanel: View {
    @Binding var name: String
    let onCreate: () -> Void
    let onCancel: () -> Void

    private var canCreate: Bool {
        !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        TVPanel(onDismiss: onCancel) {
            VStack(alignment: .leading, spacing: 0) {
                TVPanelHeader(
                    title: L10n.AppleLibrary.createPlaylist,
                    subtitle: L10n.AppleLibrary.newPlaylistSyncMessage
                )

                HStack(alignment: .top, spacing: 56) {
                    VStack(alignment: .leading, spacing: 24) {
                        TVSearchField(
                            text: $name,
                            placeholder: L10n.AppleLibrary.createPlaylistPlaceholder,
                            onSubmit: onCreate
                        )

                        TVKeyboard(
                            text: $name,
                            maxLength: 48,
                            allowCaps: true,
                            onSubmit: onCreate
                        )
                    }
                    .frame(width: 620, alignment: .leading)
                    .focusSection()

                    VStack(alignment: .leading, spacing: 12) {
                        Button(L10n.AppleLibrary.create, action: onCreate)
                            .buttonStyle(
                                TVPillButtonStyle(
                                    kind: .heroPrimary,
                                    minWidth: 260,
                                    height: 56,
                                    anchor: .leading
                                )
                            )
                            .disabled(!canCreate)

                        Button(L10n.Common.cancel, action: onCancel)
                            .buttonStyle(
                                TVPillButtonStyle(
                                    kind: .action,
                                    minWidth: 260,
                                    height: 54,
                                    anchor: .leading
                                )
                            )
                    }
                    .padding(.top, 84)
                    .focusSection()

                    Spacer(minLength: 0)
                }
                .padding(.horizontal, TVTheme.inset)

                Spacer(minLength: 0)
            }
        }
    }
}
