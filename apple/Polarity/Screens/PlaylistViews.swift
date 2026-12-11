import PolarKit
import SwiftUI

/// Formats a playlist's contents as "3 movies · 2 shows", "4 movies", or "Empty" (matching `src/components/Playlists.tsx`).
func playlistSummaryText(_ items: [PlaylistEntry]) -> String {
    guard !items.isEmpty else {
        return PolarL10n.string("apple_library.empty", defaultValue: "Empty")
    }
    let movies = items.filter { $0.kind == "movie" }.count
    let shows = items.filter { $0.kind == "series" }.count
    if movies > 0 && shows > 0 {
        let moviesLabel = PolarL10n.format(
            "apple_library.moviesCountLower",
            defaultValue: "%1$lld movies",
            Int64(movies)
        )
        let showsLabel = PolarL10n.format(
            "apple_library.showsCountLower",
            defaultValue: "%1$lld shows",
            Int64(shows)
        )
        return PolarL10n.format(
            "apple_library.playlistSummaryMoviesAndShows",
            defaultValue: "%1$@ · %2$@",
            moviesLabel,
            showsLabel
        )
    }
    if movies == items.count {
        return PolarL10n.format(
            "apple_library.moviesCountLower",
            defaultValue: "%1$lld movies",
            Int64(movies)
        )
    }
    if shows == items.count {
        return PolarL10n.format(
            "apple_library.showsCountLower",
            defaultValue: "%1$lld shows",
            Int64(shows)
        )
    }
    return L10n.Library.itemCount(count: items.count)
}

/// Formats a playlist as plain text for sharing (title, count summary, and hydrated item names only — never source links).
@MainActor
func playlistShareText(
    for playlist: PlaylistRecord,
    items: [PlaylistEntry]? = nil,
    model: AppModel? = nil
) -> String {
    let entries = items ?? playlist.items
    guard !entries.isEmpty else {
        let empty = PolarL10n.string("apple_library.empty", defaultValue: "Empty")
        return "\(playlist.name) (\(empty))"
    }
    let lines = entries.enumerated().map { idx, entry in
        let title: String
        let kind: String
        if let model {
            let resolved = model.resolvedPlaylistDisplay(for: entry)
            title = resolved.name
            kind = resolved.kind
        } else {
            if let trimmed = entry.name?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty {
                title = trimmed
            } else {
                title = entry.id
            }
            kind = entry.kind
        }
        let tag = kind == "series" ? L10n.Media.series : L10n.Media.movie
        return "\(idx + 1). \(title) (\(tag))"
    }
    return "\(playlist.name) (\(playlistSummaryText(entries)))\n\n" + lines.joined(separator: "\n")
}

// MARK: - Viewing Limit & Hydration Helpers

@MainActor
private enum PlaylistViewingLimitFilter {
    /// Synchronously filters entries using only already-cached certifications (zero blocking FFI).
    /// When a viewing limit is active, uncached entries are withheld until async resolution completes
    /// so restricted profiles never flash blocked titles or artwork.
    static func cachedAllowedEntries(
        _ entries: [PlaylistEntry],
        limit: ViewingLimit
    ) -> [PlaylistEntry] {
        guard limit.isRestricted else { return entries }
        return entries.filter { entry in
            guard let cached = ViewingLimitCertificationResolver.shared.cachedCertification(for: entry.id) else {
                return false
            }
            return limit.isAllowed(certification: cached)
        }
    }

    static func cachedAllowedSavedTitles(
        _ titles: [SavedTitle],
        limit: ViewingLimit
    ) -> [SavedTitle] {
        guard limit.isRestricted else { return titles }
        return titles.filter { title in
            guard let cached = ViewingLimitCertificationResolver.shared.cachedCertification(for: title.id) else {
                return false
            }
            return limit.isAllowed(certification: cached)
        }
    }

    /// Hydrates any unhydrated playlist entries first so certification lookup has real title names,
    /// then resolves allowed item IDs via `ViewingLimitCertificationResolver`.
    static func resolveAllowedIDs(
        for entries: [PlaylistEntry],
        limit: ViewingLimit,
        model: AppModel
    ) async -> Set<String> {
        guard limit.isRestricted else { return Set(entries.map(\.id)) }
        guard !entries.isEmpty else { return [] }
        await model.hydratePlaylistItems(entries)
        guard !Task.isCancelled else { return [] }
        var seen: Set<String> = []
        var cards: [Card] = []
        cards.reserveCapacity(entries.count)
        for entry in entries where seen.insert(entry.id).inserted {
            cards.append(model.resolvedPlaylistDisplay(for: entry).asCard)
        }
        let allowed = await ViewingLimitCertificationResolver.shared.filterCards(
            cards,
            limit: limit,
            client: model.client
        )
        return Set(allowed.map(\.id))
    }

    static func resolveAllowedIDs(
        for titles: [SavedTitle],
        limit: ViewingLimit,
        model: AppModel
    ) async -> Set<String> {
        guard limit.isRestricted else { return Set(titles.map(\.id)) }
        guard !titles.isEmpty else { return [] }
        let cards = titles.map(\.asCard)
        let allowed = await ViewingLimitCertificationResolver.shared.filterCards(
            cards,
            limit: limit,
            client: model.client
        )
        return Set(allowed.map(\.id))
    }

    /// Resolves up to 4 unique non-empty poster URLs for already-filtered playlist items.
    static func resolvedCoverPosters(
        for entries: [PlaylistEntry],
        model: AppModel
    ) -> [String] {
        var urls: [String] = []
        urls.reserveCapacity(4)
        for entry in entries {
            if let poster = model.resolvedPlaylistDisplay(for: entry).poster,
               !poster.isEmpty,
               !urls.contains(poster) {
                urls.append(poster)
                if urls.count == 4 { break }
            }
        }
        return urls
    }
}

private struct RemovedPlaylistEntrySnapshot: Sendable {
    let display: ResolvedPlaylistItemDisplay
    let originalIndex: Int
}

private struct PlaylistErrorBanner: View {
    let message: String
    let onDismiss: () -> Void

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                .foregroundStyle(PolarColors.danger)
                .accessibilityHidden(true)

            Text(CoreDiagnostics.redact(message))
                .polarText(.caption)
                .foregroundStyle(PolarColors.danger)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)

            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.polar(12, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(PolarL10n.string("apple_library.dismissErrorA11y", defaultValue: "Dismiss Error"))
        }
        .padding(.leading, 12)
        .padding(.trailing, 2)
        .padding(.vertical, 2)
        .frame(minHeight: 44)
        .background(PolarColors.danger.opacity(0.12), in: shape)
        .overlay(shape.strokeBorder(PolarColors.danger.opacity(0.28), lineWidth: 0.75))
    }
}

// MARK: - Playlist Cover Collage & Mosaic Tile

/// 2×2 poster art mosaic for playlists (up to 4 posters, pixel-exact with zero overflow).
struct PlaylistCoverCollage: View {
    let items: [PlaylistEntry]
    var size: CGFloat = 56
    var cornerRadius: CGFloat = 10
    var model: AppModel? = nil
    var resolvedPosters: [String]? = nil

    init(
        items: [PlaylistEntry],
        size: CGFloat = 56,
        cornerRadius: CGFloat = 10,
        model: AppModel? = nil,
        resolvedPosters: [String]? = nil
    ) {
        self.items = items
        self.size = size
        self.cornerRadius = cornerRadius
        self.model = model
        self.resolvedPosters = resolvedPosters
    }

    private var posters: [String] {
        if let resolvedPosters {
            return Array(resolvedPosters.filter { !$0.isEmpty }.prefix(4))
        }
        let viewingLimit = model.map { ViewingLimit.active(for: $0) }
        var urls: [String] = []
        urls.reserveCapacity(4)
        for item in items {
            if let viewingLimit, viewingLimit.isRestricted {
                guard let cached = ViewingLimitCertificationResolver.shared.cachedCertification(for: item.id),
                      viewingLimit.isAllowed(certification: cached) else {
                    continue
                }
            }
            let rawPoster: String?
            if let model {
                rawPoster = model.resolvedPlaylistDisplay(for: item).poster
            } else {
                rawPoster = item.poster
            }
            if let poster = rawPoster, !poster.isEmpty, !urls.contains(poster) {
                urls.append(poster)
                if urls.count == 4 { break }
            }
        }
        return urls
    }

    private var hydrationTaskKey: String {
        guard model != nil, resolvedPosters == nil else { return "" }
        return items.prefix(4).map(\.id).joined(separator: "|")
    }

    var body: some View {
        let gap: CGFloat = 1
        let cell = max(1, (size - gap) / 2)
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        let currentPosters = posters

        ZStack {
            if currentPosters.isEmpty {
                emptyPlaceholder(gap: gap)
            } else {
                PolarColors.canvas
                switch currentPosters.count {
                case 1:
                    PolarImage(url: currentPosters[0], maxPixelSize: max(160, Int(size * 3)))
                        .frame(width: size, height: size)
                        .clipped()
                case 2:
                    HStack(spacing: gap) {
                        PolarImage(url: currentPosters[0], maxPixelSize: max(140, Int(size * 2)))
                            .frame(width: cell, height: size)
                            .clipped()
                        PolarImage(url: currentPosters[1], maxPixelSize: max(140, Int(size * 2)))
                            .frame(width: cell, height: size)
                            .clipped()
                    }
                case 3:
                    HStack(spacing: gap) {
                        PolarImage(url: currentPosters[0], maxPixelSize: max(140, Int(size * 2)))
                            .frame(width: cell, height: size)
                            .clipped()
                        VStack(spacing: gap) {
                            PolarImage(url: currentPosters[1], maxPixelSize: max(120, Int(size * 1.5)))
                                .frame(width: cell, height: cell)
                                .clipped()
                            PolarImage(url: currentPosters[2], maxPixelSize: max(120, Int(size * 1.5)))
                                .frame(width: cell, height: cell)
                                .clipped()
                        }
                    }
                default:
                    VStack(spacing: gap) {
                        HStack(spacing: gap) {
                            PolarImage(url: currentPosters[0], maxPixelSize: max(120, Int(size * 1.5)))
                                .frame(width: cell, height: cell)
                                .clipped()
                            PolarImage(url: currentPosters[1], maxPixelSize: max(120, Int(size * 1.5)))
                                .frame(width: cell, height: cell)
                                .clipped()
                        }
                        HStack(spacing: gap) {
                            PolarImage(url: currentPosters[2], maxPixelSize: max(120, Int(size * 1.5)))
                                .frame(width: cell, height: cell)
                                .clipped()
                            PolarImage(url: currentPosters[3], maxPixelSize: max(120, Int(size * 1.5)))
                                .frame(width: cell, height: cell)
                                .clipped()
                        }
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .clipShape(shape)
        .overlay(
            shape.strokeBorder(PolarColors.hairline, lineWidth: 0.75)
        )
        .accessibilityHidden(true)
        .task(id: hydrationTaskKey) {
            guard !hydrationTaskKey.isEmpty, let model else { return }
            let previewEntries = Array(items.prefix(4))
            let needsHydration = previewEntries.contains { entry in
                let display = model.resolvedPlaylistDisplay(for: entry)
                return !display.isHydrated || display.poster == nil
            }
            if needsHydration {
                await model.hydratePlaylistItems(previewEntries)
            }
        }
    }

    private func emptyPlaceholder(gap: CGFloat) -> some View {
        ZStack {
            LinearGradient(
                colors: [PolarColors.surfaceElevated, PolarColors.surface],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )
            VStack(spacing: gap) {
                HStack(spacing: gap) {
                    PolarColors.fill1
                    PolarColors.fill2
                }
                HStack(spacing: gap) {
                    PolarColors.fill2
                    PolarColors.fill1
                }
            }
            Image(systemName: "film.stack")
                .font(.polar(max(14, size * 0.32), weight: .medium))
                .foregroundStyle(PolarColors.inkSecondary)
        }
    }
}

/// Visual mosaic tile representing a playlist in adaptive 2+ column Grid views.
struct PlaylistMosaicTile: View {
    let playlist: PlaylistRecord
    var visibleItems: [PlaylistEntry]? = nil
    var model: AppModel? = nil
    var cornerRadius: CGFloat = PolarRadii.card

    private var displayedItems: [PlaylistEntry] {
        visibleItems ?? playlist.items
    }

    private var summary: String {
        playlistSummaryText(displayedItems)
    }

    var body: some View {
        let preResolved: [String]? = if let visibleItems, let model {
            PlaylistViewingLimitFilter.resolvedCoverPosters(for: visibleItems, model: model)
        } else {
            nil
        }

        VStack(alignment: .leading, spacing: 8) {
            Color.clear
                .aspectRatio(1, contentMode: .fit)
                .overlay {
                    GeometryReader { geo in
                        let side = max(1, geo.size.width)
                        PlaylistCoverCollage(
                            items: displayedItems,
                            size: side,
                            cornerRadius: cornerRadius,
                            model: model,
                            resolvedPosters: preResolved
                        )
                    }
                }
                .contentShape(.hoverEffect, RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
                .hoverEffect(.highlight)

            VStack(alignment: .leading, spacing: 2) {
                Text(playlist.name)
                    .polarText(.headline)
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                Text(summary)
                    .polarText(.caption)
                    .monospacedDigit()
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineLimit(1)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(playlist.name), \(summary)")
    }
}

// MARK: - Reusable Playlists Collection View (Grid + List)

/// Full-featured Playlists browser with 2+ column cover-mosaic Grid mode (adaptive `min: 160` on iPad),
/// List mode (`.polarGroupedList()`, capped `maxWidth: 820` on `.regular` width), hydrated title search,
/// active profile `ViewingLimit` enforcement, create/rename/delete with confirmation, and text-only share.
struct PlaylistsCollectionView: View {
    @Bindable var model: AppModel

    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarToast) private var polarToast

    @AppStorage("polarity.playlists.viewMode") private var storedViewMode: String = ViewMode.grid.rawValue

    @State private var searchQuery = ""
    @State private var showingCreate = false
    @State private var newPlaylistName = ""
    @State private var renamingPlaylist: PlaylistRecord?
    @State private var renameText = ""
    @State private var deletingPlaylist: PlaylistRecord?
    @State private var errorMessage: String?
    @State private var allowedItemIDs: Set<String>?
    @State private var lastResolvedLimitKey = ""
    @State private var feedbackCount = 0
    @State private var isSelecting = false
    @State private var selectedIDs: Set<String> = []
    @State private var trashFrameStore = PolarTrashFrameStore()
    @State private var trashHiddenFlownIDs: Set<String> = []
    @State private var trashFadedOtherIDs: Set<String> = []
    @State private var trashRequest: PolarTrashConfirmationRequest?

    private static let maxPlaylists = 100

    private enum ViewMode: String {
        case grid
        case list
    }

    private struct CollectionSyncKey: Hashable {
        let signature: [String]
        let viewingLimitKey: String
    }

    private var viewMode: ViewMode {
        ViewMode(rawValue: storedViewMode) ?? .grid
    }

    private var isRegularWidth: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var viewingLimit: ViewingLimit {
        ViewingLimit.active(for: model)
    }

    private var syncKey: CollectionSyncKey {
        CollectionSyncKey(
            signature: model.playlists.map { "\($0.id):\($0.updatedAt):\($0.items.count)" },
            viewingLimitKey: viewingLimit.cacheKey
        )
    }

    private var trimmedNewName: String {
        String(newPlaylistName.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
    }

    private var gridColumns: [GridItem] {
        let minWidth: CGFloat = isRegularWidth ? 160 : 150
        let maxWidth: CGFloat = isRegularWidth ? 240 : 220
        let spacing: CGFloat = isRegularWidth ? 18 : 14
        return [GridItem(.adaptive(minimum: minWidth, maximum: maxWidth), spacing: spacing)]
    }

    private func visibleItems(in playlist: PlaylistRecord) -> [PlaylistEntry] {
        guard viewingLimit.isRestricted else { return playlist.items }
        if let allowedItemIDs, lastResolvedLimitKey == viewingLimit.cacheKey {
            return playlist.items.filter { allowedItemIDs.contains($0.id) }
        }
        return PlaylistViewingLimitFilter.cachedAllowedEntries(playlist.items, limit: viewingLimit)
    }

    private var filteredPlaylists: [PlaylistRecord] {
        let trimmed = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return model.playlists }
        return model.playlists.filter { playlist in
            if playlist.name.localizedStandardContains(trimmed) {
                return true
            }
            return visibleItems(in: playlist).contains { entry in
                let display = model.resolvedPlaylistDisplay(for: entry)
                return display.name.localizedStandardContains(trimmed)
                    || entry.id.localizedStandardContains(trimmed)
            }
        }
    }

    var body: some View {
        let matched = filteredPlaylists
        let trimmedQuery = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        let isSearching = !trimmedQuery.isEmpty

        Group {
            if model.playlists.isEmpty {
                ScrollView {
                    VStack(spacing: PolarSpacing.md) {
                        if let errorMessage {
                            PlaylistErrorBanner(message: errorMessage) { self.errorMessage = nil }
                        }
                        PolarEmptyState(
                            icon: "text.badge.plus",
                            title: PolarL10n.string("apple_library.playlistsCollectionEmptyTitle", defaultValue: "No Playlists Yet"),
                            message: PolarL10n.string(
                                "apple_library.playlistsCollectionEmptyMessage",
                                defaultValue: "Create curated lists of movies and series — synced across your signed-in devices."
                            ),
                            actionTitle: PolarL10n.string("apple_library.createPlaylist", defaultValue: "Create Playlist"),
                            actionIcon: "plus"
                        ) {
                            newPlaylistName = ""
                            showingCreate = true
                        }
                        .padding(.top, 20)
                    }
                    .padding(.horizontal, isRegularWidth ? 26 : PolarSpacing.md)
                    .padding(.vertical, PolarSpacing.md)
                    .frame(maxWidth: isRegularWidth ? 820 : .infinity)
                    .frame(maxWidth: .infinity)
                }
                .refreshable { await refreshAll() }
            } else if matched.isEmpty {
                ScrollView {
                    VStack(spacing: PolarSpacing.md) {
                        if let errorMessage {
                            PlaylistErrorBanner(message: errorMessage) { self.errorMessage = nil }
                        }
                        PolarEmptyState(
                            icon: "magnifyingglass",
                            title: PolarL10n.string("apple_library.noMatchingPlaylistsTitle", defaultValue: "No Matching Playlists"),
                            message: PolarL10n.string(
                                "apple_library.noMatchingPlaylistsMessage",
                                defaultValue: "Try a different playlist name or title."
                            ),
                            compact: true,
                            actionTitle: PolarL10n.string("apple_library.clearSearch", defaultValue: "Clear Search")
                        ) {
                            searchQuery = ""
                        }
                        .padding(.top, 24)
                    }
                    .padding(.horizontal, isRegularWidth ? 26 : PolarSpacing.md)
                    .frame(maxWidth: isRegularWidth ? 820 : .infinity)
                    .frame(maxWidth: .infinity)
                }
            } else if viewMode == .grid {
                ScrollView {
                    VStack(alignment: .leading, spacing: PolarSpacing.md) {
                        if let errorMessage {
                            PlaylistErrorBanner(message: errorMessage) { self.errorMessage = nil }
                        }
                        if isSearching {
                            Text(
                                PolarL10n.format(
                                    "apple_library.filteredCountPlaylists",
                                    defaultValue: "%1$lld of %2$lld playlists",
                                    Int64(matched.count),
                                    Int64(model.playlists.count)
                                )
                            )
                            .polarText(.caption)
                            .monospacedDigit()
                            .foregroundStyle(PolarColors.inkSecondary)
                        }
                        LazyVGrid(columns: gridColumns, spacing: isRegularWidth ? 20 : 16) {
                            ForEach(matched, id: \.id) { playlist in
                                let items = visibleItems(in: playlist)
                                if isSelecting {
                                    selectablePlaylistGridTile(playlist, visibleItems: items)
                                } else {
                                    NavigationLink(value: playlist) {
                                        PlaylistMosaicTile(
                                            playlist: playlist,
                                            visibleItems: items,
                                            model: model
                                        )
                                    }
                                    .buttonStyle(PosterPressStyle())
                                    .polarTrashItemVisibility(
                                        id: playlist.id,
                                        flownIDs: trashHiddenFlownIDs,
                                        fadedIDs: trashFadedOtherIDs
                                    )
                                    .contextMenu {
                                        playlistContextActions(playlist, visibleItems: items)
                                    }
                                }
                            }
                        }
                    }
                    .padding(.horizontal, isRegularWidth ? 26 : PolarSpacing.md)
                    .padding(.vertical, PolarSpacing.md)
                }
                .refreshable { await refreshAll() }
            } else {
                List {
                    if let errorMessage {
                        Section {
                            PlaylistErrorBanner(message: errorMessage) { self.errorMessage = nil }
                                .listRowInsets(EdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0))
                                .listRowBackground(Color.clear)
                                .listRowSeparator(.hidden)
                        }
                    }

                    Section {
                        ForEach(matched, id: \.id) { playlist in
                            let items = visibleItems(in: playlist)
                            let selected = selectedIDs.contains(playlist.id)
                            let rowContent = HStack(spacing: 12) {
                                if isSelecting {
                                    PolarSelectCheckBadge(selected: selected)
                                }
                                PlaylistCoverCollage(
                                    items: items,
                                    size: 56,
                                    cornerRadius: 10,
                                    model: model,
                                    resolvedPosters: PlaylistViewingLimitFilter.resolvedCoverPosters(
                                        for: items,
                                        model: model
                                    )
                                )
                                .polarTrashSource(id: playlist.id, active: isSelecting)
                                .scaleEffect(isSelecting && selected && !reduceMotion ? 0.94 : 1.0)
                                .animation(
                                    reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.24),
                                    value: selected
                                )
                                .polarTrashItemVisibility(
                                    id: playlist.id,
                                    flownIDs: trashHiddenFlownIDs,
                                    fadedIDs: trashFadedOtherIDs
                                )
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(playlist.name)
                                        .polarText(.headline)
                                        .foregroundStyle(PolarColors.ink)
                                        .lineLimit(1)
                                    Text(playlistSummaryText(items))
                                        .polarText(.caption)
                                        .monospacedDigit()
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                                Spacer(minLength: 8)
                            }
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())

                            Group {
                                if isSelecting {
                                    Button {
                                        toggleSelection(playlist.id)
                                    } label: {
                                        rowContent
                                    }
                                    .buttonStyle(.plain)
                                    .accessibilityLabel("\(playlist.name), \(playlistSummaryText(items))")
                                    .accessibilityAddTraits(selected ? .isSelected : [])
                                } else {
                                    NavigationLink(value: playlist) {
                                        rowContent
                                    }
                                    .contextMenu {
                                        playlistContextActions(playlist, visibleItems: items)
                                    }
                                    .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                                        Button(role: .destructive) {
                                            deletingPlaylist = playlist
                                        } label: {
                                            Label(L10n.Common.delete, systemImage: "trash")
                                        }
                                        Button {
                                            renameText = playlist.name
                                            renamingPlaylist = playlist
                                        } label: {
                                            Label(
                                                PolarL10n.string("apple_library.rename", defaultValue: "Rename"),
                                                systemImage: "pencil"
                                            )
                                        }
                                        .tint(PolarColors.inkSecondary)
                                    }
                                }
                            }
                            .polarGroupedRow()
                        }
                    } header: {
                        if isSearching {
                            PolarGroupedSectionHeader(
                                PolarL10n.format(
                                    "apple_library.filteredCountPlaylists",
                                    defaultValue: "%1$lld of %2$lld playlists",
                                    Int64(matched.count),
                                    Int64(model.playlists.count)
                                )
                            )
                        }
                    }
                }
                .listStyle(.insetGrouped)
                .polarGroupedList()
                .frame(maxWidth: isRegularWidth ? 820 : .infinity)
                .frame(maxWidth: .infinity)
                .refreshable { await refreshAll() }
            }
        }
        .coordinateSpace(name: PolarTrashCoordinateSpace.name)
        .onPreferenceChange(PolarTrashFramesPreferenceKey.self) { frames in
            trashFrameStore.update(frames)
        }
        .polarTrashPresenter(request: $trashRequest)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if isSelecting {
                let matchedIDs = matched.map(\.id)
                let selectedCount = matchedIDs.filter { selectedIDs.contains($0) }.count
                let allSelected = !matchedIDs.isEmpty && selectedCount == matchedIDs.count
                PolarTrashSelectBar(
                    selectedCount: selectedCount,
                    allSelected: allSelected,
                    hasItems: !matchedIDs.isEmpty,
                    verb: L10n.Common.delete,
                    singularNoun: PolarL10n.string("apple_library.nounPlaylistSingular", defaultValue: "playlist"),
                    pluralNoun: PolarL10n.string("apple_library.nounPlaylistPlural", defaultValue: "playlists"),
                    isPaused: trashRequest != nil,
                    onBack: { exitSelectionMode() },
                    onToggleAll: { toggleSelectAll(matchedIDs: matchedIDs) },
                    onDelete: { launchTrashConfirmation(from: matched) }
                )
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.ui, reduced: reduceMotion), value: isSelecting)
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(
            isSelecting
                ? (
                    selectedIDs.isEmpty
                        ? PolarL10n.string("apple_library.selectPlaylists", defaultValue: "Select Playlists")
                        : PolarL10n.format(
                            "apple_library.selectedCount",
                            defaultValue: "%1$lld Selected",
                            Int64(selectedIDs.count)
                        )
                )
                : L10n.Library.playlists
        )
        .navigationBarTitleDisplayMode(isSelecting ? .inline : .large)
        .searchable(
            text: $searchQuery,
            placement: .navigationBarDrawer(displayMode: .automatic),
            prompt: PolarL10n.string("apple_library.searchPlaylistsPrompt", defaultValue: "Search playlists or titles")
        )
        .scrollDismissesKeyboard(.interactively)
        .sensoryFeedback(.selection, trigger: feedbackCount)
        .onChange(of: matched.map(\.id)) { _, validIDs in
            guard isSelecting else { return }
            if validIDs.isEmpty {
                exitSelectionMode()
                return
            }
            let validSet = Set(validIDs)
            let pruned = selectedIDs.intersection(validSet)
            if pruned != selectedIDs {
                selectedIDs = pruned
            }
        }
        .toolbar {
            if isSelecting {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        exitSelectionMode()
                    } label: {
                        Text(L10n.Common.done)
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .keyboardShortcut(.escape, modifiers: [])
                }
            } else {
                if !matched.isEmpty {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button {
                            enterSelectionMode()
                        } label: {
                            Image(systemName: "checkmark.circle")
                                .font(.system(size: 16, weight: .medium))
                                .foregroundStyle(PolarColors.ink)
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .accessibilityLabel(
                            PolarL10n.string("apple_library.selectPlaylists", defaultValue: "Select Playlists")
                        )
                    }
                }

                if !model.playlists.isEmpty {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button {
                            toggleViewMode()
                        } label: {
                            Image(systemName: viewMode == .grid ? "list.bullet" : "square.grid.2x2")
                                .font(.system(size: 16, weight: .medium))
                                .foregroundStyle(PolarColors.ink)
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .accessibilityLabel(
                            viewMode == .grid
                                ? PolarL10n.string("apple_library.switchToListView", defaultValue: "Switch to List View")
                                : PolarL10n.string("apple_library.switchToGridView", defaultValue: "Switch to Grid View")
                        )
                    }
                }

                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        newPlaylistName = ""
                        showingCreate = true
                    } label: {
                        Image(systemName: "plus")
                            .font(.system(size: 16, weight: .medium))
                            .foregroundStyle(PolarColors.ink)
                            .frame(minWidth: 44, minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .disabled(model.playlists.count >= Self.maxPlaylists)
                    .keyboardShortcut("n", modifiers: .command)
                    .accessibilityLabel(
                        PolarL10n.string("apple_library.createPlaylist", defaultValue: "Create Playlist")
                    )
                }
            }
        }
        .task(id: syncKey) {
            await hydrateAndFilter()
        }
        .alert(L10n.Library.newPlaylist, isPresented: $showingCreate) {
            TextField(
                PolarL10n.string("apple_library.playlistNamePlaceholder", defaultValue: "Playlist Name"),
                text: $newPlaylistName
            )
            Button(PolarL10n.string("apple_library.create", defaultValue: "Create")) {
                createPlaylist()
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        } message: {
            Text(
                PolarL10n.string(
                    "apple_library.playlistNameMaxLengthMessage",
                    defaultValue: "Choose a name (up to 60 characters)."
                )
            )
        }
        .alert(
            PolarL10n.string("apple_library.renamePlaylist", defaultValue: "Rename Playlist"),
            isPresented: Binding(
                get: { renamingPlaylist != nil },
                set: { if !$0 { renamingPlaylist = nil } }
            )
        ) {
            TextField(
                PolarL10n.string("apple_library.playlistNamePlaceholder", defaultValue: "Playlist Name"),
                text: $renameText
            )
            Button(L10n.Common.save) {
                commitRename()
            }
            Button(L10n.Common.cancel, role: .cancel) { renamingPlaylist = nil }
        } message: {
            Text(
                PolarL10n.string(
                    "apple_library.playlistRenameMaxLengthMessage",
                    defaultValue: "Choose a new name (up to 60 characters)."
                )
            )
        }
        .confirmationDialog(
            PolarL10n.format(
                "apple_library.deleteNamedConfirmTitle",
                defaultValue: "Delete \"%1$@\"?",
                deletingPlaylist?.name ?? PolarL10n.string("apple_library.playlistSingular", defaultValue: "Playlist")
            ),
            isPresented: Binding(
                get: { deletingPlaylist != nil },
                set: { if !$0 { deletingPlaylist = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button(
                PolarL10n.string("apple_library.deletePlaylist", defaultValue: "Delete Playlist"),
                role: .destructive
            ) {
                commitDelete()
            }
            Button(L10n.Common.cancel, role: .cancel) { deletingPlaylist = nil }
        } message: {
            Text(
                PolarL10n.string(
                    "apple_library.deletePlaylistNote",
                    defaultValue: "Deleting a playlist doesn't remove its titles from My List or Watched."
                )
            )
        }
    }

    private func selectablePlaylistGridTile(
        _ playlist: PlaylistRecord,
        visibleItems: [PlaylistEntry]
    ) -> some View {
        let selected = selectedIDs.contains(playlist.id)
        let preResolved = PlaylistViewingLimitFilter.resolvedCoverPosters(
            for: visibleItems,
            model: model
        )
        return Button {
            toggleSelection(playlist.id)
        } label: {
            VStack(alignment: .leading, spacing: 8) {
                ZStack(alignment: .topTrailing) {
                    Color.clear
                        .aspectRatio(1, contentMode: .fit)
                        .overlay {
                            GeometryReader { geo in
                                let side = max(1, geo.size.width)
                                PlaylistCoverCollage(
                                    items: visibleItems,
                                    size: side,
                                    cornerRadius: PolarRadii.card,
                                    model: model,
                                    resolvedPosters: preResolved
                                )
                            }
                        }
                        .polarTrashSource(id: playlist.id, active: isSelecting)
                        .scaleEffect(selected && !reduceMotion ? 0.94 : 1.0)
                        .animation(
                            reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.24),
                            value: selected
                        )

                    PolarSelectCheckBadge(selected: selected)
                        .padding(8)
                }

                VStack(alignment: .leading, spacing: 2) {
                    Text(playlist.name)
                        .polarText(.headline)
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(1)
                    Text(playlistSummaryText(visibleItems))
                        .polarText(.caption)
                        .monospacedDigit()
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .polarTrashItemVisibility(
            id: playlist.id,
            flownIDs: trashHiddenFlownIDs,
            fadedIDs: trashFadedOtherIDs
        )
        .accessibilityLabel("\(playlist.name), \(playlistSummaryText(visibleItems))")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    @ViewBuilder
    private func playlistContextActions(_ playlist: PlaylistRecord, visibleItems: [PlaylistEntry]) -> some View {
        Button {
            renameText = playlist.name
            renamingPlaylist = playlist
        } label: {
            Label(
                PolarL10n.string("apple_library.renamePlaylist", defaultValue: "Rename Playlist"),
                systemImage: "pencil"
            )
        }

        if !visibleItems.isEmpty {
            ShareLink(item: playlistShareText(for: playlist, items: visibleItems, model: model)) {
                Label(
                    PolarL10n.string("apple_library.shareList", defaultValue: "Share List"),
                    systemImage: "square.and.arrow.up"
                )
            }
        }

        Button {
            enterSelectionMode(initialID: playlist.id)
        } label: {
            Label(
                PolarL10n.string("apple_library.selectPlaylists", defaultValue: "Select Playlists"),
                systemImage: "checkmark.circle"
            )
        }

        Divider()

        Button(role: .destructive) {
            deletingPlaylist = playlist
        } label: {
            Label(
                PolarL10n.string("apple_library.deletePlaylist", defaultValue: "Delete Playlist"),
                systemImage: "trash"
            )
        }
    }

    private func enterSelectionMode(initialID: String? = nil) {
        if let initialID {
            selectedIDs = [initialID]
        } else {
            selectedIDs.removeAll()
        }
        isSelecting = true
        feedbackCount += 1
    }

    private func exitSelectionMode() {
        isSelecting = false
        selectedIDs.removeAll()
        trashHiddenFlownIDs.removeAll()
        trashFadedOtherIDs.removeAll()
        feedbackCount += 1
    }

    private func toggleSelection(_ id: String) {
        if selectedIDs.contains(id) {
            selectedIDs.remove(id)
        } else {
            selectedIDs.insert(id)
        }
        feedbackCount += 1
    }

    private func toggleSelectAll(matchedIDs: [String]) {
        let allSelected = !matchedIDs.isEmpty && matchedIDs.allSatisfy { selectedIDs.contains($0) }
        if allSelected {
            selectedIDs.removeAll()
        } else {
            selectedIDs = Set(matchedIDs)
        }
        feedbackCount += 1
    }

    private func launchTrashConfirmation(from matched: [PlaylistRecord]) {
        let targets = matched.filter { selectedIDs.contains($0.id) }
        guard !targets.isEmpty else { return }
        let frames = trashFrameStore.frames
        let payloads: [PolarTrashCardPayload] = targets.map { playlist in
            let items = visibleItems(in: playlist)
            let posters = PlaylistViewingLimitFilter.resolvedCoverPosters(for: items, model: model)
            return PolarTrashCardPayload(
                id: playlist.id,
                title: playlist.name,
                posterURLs: posters,
                sourceRect: frames[playlist.id] ?? .zero,
                cornerRadius: viewMode == .list ? 10 : PolarRadii.card,
                fallbackAspectRatio: 1.0,
                placeholderIcon: "film.stack",
                isPlaylistMosaic: true
            )
        }
        let flown = PolarTrashCardPayload.selectFlownCards(from: payloads, maxCount: 3)
        let flownIDs = Set(flown.map(\.id))
        let allIDs = Set(targets.map(\.id))
        let fadedIDs = allIDs.subtracting(flownIDs)
        let count = targets.count

        trashHiddenFlownIDs = flownIDs
        trashFadedOtherIDs = fadedIDs

        trashRequest = PolarTrashConfirmationRequest(
            cards: flown,
            title: count == 1
                ? PolarL10n.string("apple_library.deletePlaylist", defaultValue: "Delete Playlist")
                : PolarL10n.string("apple_library.deletePlaylists", defaultValue: "Delete Playlists"),
            body: PolarL10n.format(
                "apple_library.trashDeletePlaylistsBody",
                defaultValue: "%1$lld selected playlists will be deleted from this profile.",
                Int64(count)
            ),
            note: PolarL10n.string(
                "apple_library.deletePlaylistNote",
                defaultValue: "Deleting a playlist doesn't remove its titles from My List or Watched."
            ),
            actionTitle: PolarL10n.format(
                "apple_library.deletePlaylistsCountAction",
                defaultValue: "Delete %1$lld Playlists",
                Int64(count)
            ),
            onConfirm: {
                var deleted = 0
                for target in targets {
                    do {
                        try model.deletePlaylist(id: target.id)
                        deleted += 1
                    } catch {
                        errorMessage = CoreDiagnostics.redact(error.localizedDescription)
                    }
                }
                if deleted > 0 {
                    errorMessage = nil
                    feedbackCount += 1
                    if deleted == 1, let single = targets.first {
                        polarToast?.show(
                            PolarL10n.format("apple_library.toastDeletedNamed", defaultValue: "Deleted \"%1$@\"", single.name),
                            tone: .info
                        )
                    } else {
                        polarToast?.show(
                            PolarL10n.format(
                                "apple_library.toastDeletedPlaylistsCount",
                                defaultValue: "Deleted %1$lld playlists",
                                Int64(deleted)
                            ),
                            tone: .info
                        )
                    }
                }
            },
            onFinished: { confirmed in
                trashRequest = nil
                trashHiddenFlownIDs.removeAll()
                trashFadedOtherIDs.removeAll()
                if confirmed {
                    selectedIDs.removeAll()
                    isSelecting = false
                }
            }
        )
    }

    private func toggleViewMode() {
        let next: ViewMode = viewMode == .grid ? .list : .grid
        if reduceMotion {
            storedViewMode = next.rawValue
        } else {
            withAnimation(PolarMotion.quick) {
                storedViewMode = next.rawValue
            }
        }
        feedbackCount += 1
    }

    private func hydrateAndFilter() async {
        await model.hydrateAllPlaylists()
        guard !Task.isCancelled else { return }
        let limit = viewingLimit
        if limit.isRestricted {
            let allEntries = model.playlists.flatMap(\.items)
            let allowed = await PlaylistViewingLimitFilter.resolveAllowedIDs(
                for: allEntries,
                limit: limit,
                model: model
            )
            guard !Task.isCancelled else { return }
            allowedItemIDs = allowed
            lastResolvedLimitKey = limit.cacheKey
        } else {
            allowedItemIDs = nil
            lastResolvedLimitKey = limit.cacheKey
        }
    }

    private func refreshAll() async {
        if model.accountStatus.signedIn {
            await model.syncNow()
        }
        await hydrateAndFilter()
    }

    private func createPlaylist() {
        let name = trimmedNewName
        guard !name.isEmpty, model.playlists.count < Self.maxPlaylists else { return }
        do {
            _ = try model.createPlaylist(name: name)
            newPlaylistName = ""
            errorMessage = nil
            feedbackCount += 1
            polarToast?.show(
                PolarL10n.format("apple_library.toastCreatedNamed", defaultValue: "Created \"%1$@\"", name),
                tone: .success
            )
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func commitRename() {
        guard let target = renamingPlaylist else { return }
        let trimmed = String(renameText.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
        renamingPlaylist = nil
        guard !trimmed.isEmpty else { return }
        do {
            try model.renamePlaylist(id: target.id, name: trimmed)
            errorMessage = nil
            feedbackCount += 1
            polarToast?.show(
                PolarL10n.format("apple_library.toastRenamedNamed", defaultValue: "Renamed to \"%1$@\"", trimmed),
                tone: .success
            )
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func commitDelete() {
        guard let target = deletingPlaylist else { return }
        deletingPlaylist = nil
        do {
            try model.deletePlaylist(id: target.id)
            errorMessage = nil
            feedbackCount += 1
            polarToast?.show(
                PolarL10n.format("apple_library.toastDeletedNamed", defaultValue: "Deleted \"%1$@\"", target.name),
                tone: .info
            )
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }
}

// MARK: - Playlist Detail View

/// Displays a single playlist with cover mosaic header, synced metadata hydration, active `ViewingLimit`
/// filtering, grid/list modes, iPad `.regular` adaptation, native drag-to-reorder, swipe-to-remove with
/// 6.5s Undo toast, My List quick-add, text-only share, rename, and confirmed delete.
struct PlaylistDetailView: View {
    let playlistId: String
    @Bindable var model: AppModel

    @Environment(\.dismiss) private var dismiss
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarToast) private var polarToast
    @Environment(\.polarAccent) private var polarAccent
    @Environment(\.polarWatchedThreshold) private var watchedThreshold

    @AppStorage("polarity.playlistDetail.viewMode") private var storedViewMode: String = DisplayMode.list.rawValue

    @State private var showingRename = false
    @State private var renameText = ""
    @State private var confirmingDelete = false
    @State private var addTitlesTarget: AddTitlesTarget?
    @State private var searchQuery = ""
    @State private var kindFilter: KindFilter = .all
    @State private var sortOrder: SortOrder = .custom
    @State private var editMode: EditMode = .inactive
    @State private var errorMessage: String?
    @State private var feedbackCount = 0
    @State private var isHydrating = false
    @State private var isFilteringViewingLimit = false
    @State private var allowedItemIDs: Set<String>?
    @State private var lastResolvedLimitKey = ""
    @State private var isSelecting = false
    @State private var selectedIDs: Set<String> = []
    @State private var trashFrameStore = PolarTrashFrameStore()
    @State private var trashHiddenFlownIDs: Set<String> = []
    @State private var trashFadedOtherIDs: Set<String> = []
    @State private var trashRequest: PolarTrashConfirmationRequest?

    private enum DisplayMode: String {
        case list
        case grid
    }

    private enum KindFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case movie = "Movies"
        case series = "Shows"
        var id: String { rawValue }

        var label: String {
            switch self {
            case .all: PolarL10n.string("apple_library.filterAll", defaultValue: "All")
            case .movie: L10n.Nav.movies
            case .series: PolarL10n.string("apple_library.shows", defaultValue: "Shows")
            }
        }
    }

    private enum SortOrder: String, CaseIterable, Identifiable {
        case custom = "Custom Order"
        case title = "Title A–Z"
        case unwatched = "Unwatched First"
        var id: String { rawValue }

        var label: String {
            switch self {
            case .custom: PolarL10n.string("apple_library.sortCustomOrder", defaultValue: "Custom Order")
            case .title: PolarL10n.string("apple_library.sortTitleAsc", defaultValue: "Title A–Z")
            case .unwatched: PolarL10n.string("apple_library.sortUnwatchedFirst", defaultValue: "Unwatched First")
            }
        }
    }

    private struct AddTitlesTarget: Identifiable {
        let id: String
        let name: String
    }

    private struct SyncKey: Hashable {
        let playlistId: String
        let itemIDs: [String]
        let viewingLimitKey: String
    }

    private var viewMode: DisplayMode {
        DisplayMode(rawValue: storedViewMode) ?? .list
    }

    private var isRegularWidth: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var horizontalGutter: CGFloat {
        isRegularWidth ? 26 : PolarSpacing.md
    }

    private var viewingLimit: ViewingLimit {
        ViewingLimit.active(for: model)
    }

    private var playlist: PlaylistRecord? {
        model.playlists.first { $0.id == playlistId }
    }

    private var syncKey: SyncKey {
        SyncKey(
            playlistId: playlistId,
            itemIDs: playlist?.items.map(\.id) ?? [],
            viewingLimitKey: viewingLimit.cacheKey
        )
    }

    private var trimmedQuery: String {
        searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var isFiltered: Bool {
        kindFilter != .all || !trimmedQuery.isEmpty
    }

    private var canReorder: Bool {
        !isFiltered && sortOrder == .custom
    }

    private var watchedMetaIDs: Set<String> {
        var ids: Set<String> = []
        for entry in model.watchHistory where entry.progressFraction >= watchedThreshold {
            ids.insert(entry.metaId)
        }
        return ids
    }

    private var activeResumeByMetaID: [String: Resume] {
        var map: [String: Resume] = [:]
        map.reserveCapacity(model.continueWatching.count)
        for entry in model.continueWatching where map[entry.metaId] == nil {
            map[entry.metaId] = entry
        }
        return map
    }

    private func visibleItems(in playlist: PlaylistRecord) -> [PlaylistEntry] {
        guard viewingLimit.isRestricted else { return playlist.items }
        if let allowedItemIDs, lastResolvedLimitKey == viewingLimit.cacheKey {
            return playlist.items.filter { allowedItemIDs.contains($0.id) }
        }
        return PlaylistViewingLimitFilter.cachedAllowedEntries(playlist.items, limit: viewingLimit)
    }

    private func displayedItems(from visible: [PlaylistEntry], watched: Set<String>) -> [PlaylistEntry] {
        let query = trimmedQuery
        let filtered = visible.filter { entry in
            let display = model.resolvedPlaylistDisplay(for: entry)
            switch kindFilter {
            case .all: break
            case .movie: if display.kind != "movie" { return false }
            case .series: if display.kind != "series" { return false }
            }
            if !query.isEmpty {
                return display.name.localizedStandardContains(query)
                    || entry.id.localizedStandardContains(query)
            }
            return true
        }
        switch sortOrder {
        case .custom:
            return filtered
        case .title:
            return filtered.sorted { lhs, rhs in
                let a = model.resolvedPlaylistDisplay(for: lhs).name
                let b = model.resolvedPlaylistDisplay(for: rhs).name
                return a.localizedStandardCompare(b) == .orderedAscending
            }
        case .unwatched:
            return filtered.filter { !watched.contains($0.id) }
                + filtered.filter { watched.contains($0.id) }
        }
    }

    private var gridColumns: [GridItem] {
        let minWidth: CGFloat = isRegularWidth
            ? max(160, cardStyle.posterWidth)
            : max(104, cardStyle.posterWidth - 2)
        let spacing: CGFloat = isRegularWidth ? 16 : 12
        return [GridItem(.adaptive(minimum: minWidth, maximum: minWidth * 1.45), spacing: spacing)]
    }

    var body: some View {
        Group {
            if let playlist {
                let visible = visibleItems(in: playlist)
                let watched = watchedMetaIDs
                let resumes = activeResumeByMetaID
                let items = displayedItems(from: visible, watched: watched)
                let hiddenByLimit = max(0, playlist.items.count - visible.count)
                let hasMixedKinds = visible.contains { model.resolvedPlaylistDisplay(for: $0).kind == "movie" }
                    && visible.contains { model.resolvedPlaylistDisplay(for: $0).kind == "series" }
                let showFilterBar = hasMixedKinds || kindFilter != .all || sortOrder != .custom

                let isViewingLimitLoading = viewingLimit.isRestricted && isFilteringViewingLimit && visible.isEmpty
                Group {
                    if playlist.items.isEmpty {
                        emptyPlaylistScrollView(playlist: playlist)
                            .transition(.opacity)
                    } else if isViewingLimitLoading {
                        loadingViewingLimitView(playlist: playlist)
                            .transition(.opacity)
                    } else if visible.isEmpty && hiddenByLimit > 0 {
                        restrictedEmptyScrollView(playlist: playlist, hiddenCount: hiddenByLimit)
                            .transition(.opacity)
                    } else if viewMode == .grid {
                        gridModeContent(
                            playlist: playlist,
                            visible: visible,
                            items: items,
                            watched: watched,
                            resumes: resumes,
                            hiddenByLimit: hiddenByLimit,
                            hasMixedKinds: hasMixedKinds,
                            showFilterBar: showFilterBar
                        )
                        .transition(.opacity)
                    } else {
                        listModeContent(
                            playlist: playlist,
                            visible: visible,
                            items: items,
                            watched: watched,
                            resumes: resumes,
                            hiddenByLimit: hiddenByLimit,
                            hasMixedKinds: hasMixedKinds,
                            showFilterBar: showFilterBar
                        )
                        .transition(.opacity)
                    }
                }
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: isViewingLimitLoading)
            } else {
                PolarEmptyState(
                    icon: "trash",
                    title: PolarL10n.string("apple_library.playlistDeletedTitle", defaultValue: "Playlist Deleted"),
                    message: PolarL10n.string(
                        "apple_library.playlistDeletedMessage",
                        defaultValue: "This playlist is no longer available."
                    )
                )
            }
        }
        .coordinateSpace(name: PolarTrashCoordinateSpace.name)
        .onPreferenceChange(PolarTrashFramesPreferenceKey.self) { frames in
            trashFrameStore.update(frames)
        }
        .polarTrashPresenter(request: $trashRequest)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if isSelecting, let playlist {
                let visible = visibleItems(in: playlist)
                let watched = watchedMetaIDs
                let items = displayedItems(from: visible, watched: watched)
                let itemIDs = items.map(\.id)
                let selectedCount = itemIDs.filter { selectedIDs.contains($0) }.count
                let allSelected = !itemIDs.isEmpty && selectedCount == itemIDs.count
                PolarTrashSelectBar(
                    selectedCount: selectedCount,
                    allSelected: allSelected,
                    hasItems: !itemIDs.isEmpty,
                    verb: L10n.Common.remove,
                    singularNoun: PolarL10n.string("apple_library.nounTitleSingular", defaultValue: "title"),
                    pluralNoun: PolarL10n.string("apple_library.nounTitlePlural", defaultValue: "titles"),
                    isPaused: trashRequest != nil,
                    onBack: { exitSelectionMode() },
                    onToggleAll: { toggleSelectAll(itemIDs: itemIDs) },
                    onDelete: { launchRemoveTrashConfirmation(from: items, in: playlist) }
                )
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.ui, reduced: reduceMotion), value: isSelecting)
        .searchable(
            text: $searchQuery,
            placement: .navigationBarDrawer(displayMode: .automatic),
            prompt: PolarL10n.format(
                "apple_library.searchInNamedPrompt",
                defaultValue: "Search in %1$@",
                playlist?.name ?? PolarL10n.string("apple_library.playlistSingular", defaultValue: "Playlist")
            )
        )
        .scrollDismissesKeyboard(.interactively)
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(
            isSelecting
                ? (
                    selectedIDs.isEmpty
                        ? PolarL10n.string("apple_library.selectTitles", defaultValue: "Select Titles")
                        : PolarL10n.format(
                            "apple_library.selectedCount",
                            defaultValue: "%1$lld Selected",
                            Int64(selectedIDs.count)
                        )
                )
                : (playlist?.name ?? PolarL10n.string("apple_library.playlistSingular", defaultValue: "Playlist"))
        )
        .navigationBarTitleDisplayMode(.inline)
        .sensoryFeedback(.selection, trigger: feedbackCount)
        .task(id: syncKey) {
            await syncHydrationAndViewingLimit()
        }
        .onChange(of: playlist?.items.map(\.id) ?? []) { _, validIDs in
            guard isSelecting else { return }
            if validIDs.isEmpty {
                exitSelectionMode()
                return
            }
            let validSet = Set(validIDs)
            let pruned = selectedIDs.intersection(validSet)
            if pruned != selectedIDs {
                selectedIDs = pruned
            }
        }
        .onChange(of: storedViewMode) { _, _ in
            if viewMode != .list, editMode == .active {
                editMode = .inactive
            }
        }
        .onChange(of: canReorder) { _, allowed in
            if !allowed, editMode == .active {
                editMode = .inactive
            }
        }
        .toolbar {
            playlistToolbar
        }
        .alert(
            PolarL10n.string("apple_library.renamePlaylist", defaultValue: "Rename Playlist"),
            isPresented: $showingRename
        ) {
            TextField(
                PolarL10n.string("apple_library.playlistNamePlaceholder", defaultValue: "Playlist Name"),
                text: $renameText
            )
            Button(L10n.Common.save) {
                let trimmed = String(renameText.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
                guard !trimmed.isEmpty else { return }
                do {
                    try model.renamePlaylist(id: playlistId, name: trimmed)
                    errorMessage = nil
                    feedbackCount += 1
                    polarToast?.show(
                        PolarL10n.format("apple_library.toastRenamedNamed", defaultValue: "Renamed to \"%1$@\"", trimmed),
                        tone: .success
                    )
                } catch {
                    errorMessage = CoreDiagnostics.redact(error.localizedDescription)
                }
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        } message: {
            Text(
                PolarL10n.string(
                    "apple_library.playlistRenameMaxLengthMessage",
                    defaultValue: "Choose a new name (up to 60 characters)."
                )
            )
        }
        .confirmationDialog(
            PolarL10n.format(
                "apple_library.deleteNamedConfirmTitle",
                defaultValue: "Delete \"%1$@\"?",
                playlist?.name ?? PolarL10n.string("apple_library.playlistSingular", defaultValue: "Playlist")
            ),
            isPresented: $confirmingDelete,
            titleVisibility: .visible
        ) {
            Button(
                PolarL10n.string("apple_library.deletePlaylist", defaultValue: "Delete Playlist"),
                role: .destructive
            ) {
                let deletedName = playlist?.name ?? PolarL10n.string("apple_library.playlistSingular", defaultValue: "Playlist")
                do {
                    try model.deletePlaylist(id: playlistId)
                    polarToast?.show(
                        PolarL10n.format("apple_library.toastDeletedNamed", defaultValue: "Deleted \"%1$@\"", deletedName),
                        tone: .info
                    )
                    dismiss()
                } catch {
                    errorMessage = CoreDiagnostics.redact(error.localizedDescription)
                }
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        } message: {
            Text(
                PolarL10n.string(
                    "apple_library.deletePlaylistNote",
                    defaultValue: "Deleting a playlist doesn't remove its titles from My List or Watched."
                )
            )
        }
        .sheet(item: $addTitlesTarget) { target in
            AddFromMyListSheet(playlistId: target.id, playlistName: target.name, model: model)
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .environment(\.polarToast, polarToast)
                .tint(PolarColors.ink)
        }
    }

    // MARK: - Sub-Layouts

    private func emptyPlaylistScrollView(playlist: PlaylistRecord) -> some View {
        ScrollView {
            VStack(spacing: PolarSpacing.lg) {
                headerCard(playlist, visibleItems: [], watchedCount: 0)
                if let errorMessage {
                    PlaylistErrorBanner(message: errorMessage) { self.errorMessage = nil }
                }
                PolarEmptyState(
                    icon: "film.stack",
                    title: PolarL10n.string("apple_library.emptyPlaylistTitle", defaultValue: "Empty Playlist"),
                    message: PolarL10n.string(
                        "apple_library.emptyPlaylistMessage",
                        defaultValue: "Add movies or series from any title page, or pick titles from My List."
                    ),
                    actionTitle: model.library.isEmpty
                        ? nil
                        : PolarL10n.string("apple_library.addFromMyList", defaultValue: "Add from My List"),
                    actionIcon: model.library.isEmpty ? nil : "plus",
                    action: model.library.isEmpty
                        ? nil
                        : { addTitlesTarget = AddTitlesTarget(id: playlist.id, name: playlist.name) }
                )
                .padding(.top, 12)
            }
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, PolarSpacing.md)
            .frame(maxWidth: isRegularWidth ? 820 : .infinity)
            .frame(maxWidth: .infinity)
        }
        .refreshable { await refreshDetail() }
    }

    private func loadingViewingLimitView(playlist: PlaylistRecord) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: PolarSpacing.md) {
                headerCard(playlist, visibleItems: [], watchedCount: 0)
                if viewMode == .grid {
                    PolarCardGridSkeleton(
                        count: 6,
                        minItemWidth: isRegularWidth ? 160 : 108,
                        showTitles: cardStyle.showTitles,
                        staggerOffset: 0
                    )
                    .padding(.top, 4)
                } else {
                    PolarSpinner(label: PolarL10n.string("apple_library.loadingPlaylist", defaultValue: "Loading playlist…"))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, PolarSpacing.xl)
                }
            }
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, PolarSpacing.md)
            .frame(maxWidth: isRegularWidth && viewMode == .list ? 820 : .infinity)
            .frame(maxWidth: .infinity)
        }
        .scrollDisabled(true)
    }

    private func restrictedEmptyScrollView(playlist: PlaylistRecord, hiddenCount: Int) -> some View {
        ScrollView {
            VStack(spacing: PolarSpacing.lg) {
                headerCard(playlist, visibleItems: [], watchedCount: 0)
                PolarEmptyState(
                    icon: "lock.shield",
                    title: PolarL10n.string("apple_library.restrictedTitle", defaultValue: "Not Shown at This Limit"),
                    message: PolarL10n.format(
                        "apple_library.restrictedHiddenMessage",
                        defaultValue: "%1$lld titles are hidden. %2$@.",
                        Int64(hiddenCount),
                        ViewingLimit.notice
                    )
                )
                .padding(.top, 12)
            }
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, PolarSpacing.md)
            .frame(maxWidth: isRegularWidth ? 820 : .infinity)
            .frame(maxWidth: .infinity)
        }
        .refreshable { await refreshDetail() }
    }

    private func gridModeContent(
        playlist: PlaylistRecord,
        visible: [PlaylistEntry],
        items: [PlaylistEntry],
        watched: Set<String>,
        resumes: [String: Resume],
        hiddenByLimit: Int,
        hasMixedKinds: Bool,
        showFilterBar: Bool
    ) -> some View {
        let watchedCount = visible.filter { watched.contains($0.id) }.count

        return ScrollView {
            VStack(alignment: .leading, spacing: PolarSpacing.md) {
                headerCard(playlist, visibleItems: visible, watchedCount: watchedCount)

                if let errorMessage {
                    PlaylistErrorBanner(message: errorMessage) { self.errorMessage = nil }
                }

                if hiddenByLimit > 0 {
                    viewingLimitNotice(hiddenCount: hiddenByLimit)
                }

                if showFilterBar {
                    filterChipsBar(hasMixedKinds: hasMixedKinds)
                }

                if isFiltered && !items.isEmpty {
                    countSummaryRow(shown: items.count, total: visible.count)
                }

                if items.isEmpty {
                    emptyFilterState
                } else {
                    LazyVGrid(columns: gridColumns, spacing: isRegularWidth ? 18 : 14) {
                        ForEach(Array(items.enumerated()), id: \.element.id) { idx, entry in
                            let display = model.resolvedPlaylistDisplay(for: entry)
                            let card = display.asCard
                            if isSelecting {
                                selectableGridPosterTile(
                                    entry: entry,
                                    card: card,
                                    progress: resumes[entry.id]?.progressFraction
                                )
                            } else {
                                TitleDrawerButton(
                                    card: card,
                                    imageURL: display.poster,
                                    cornerRadius: PolarRadii.poster
                                ) {
                                    PosterCard(
                                        card: card,
                                        isSaved: model.isSaved(card.id),
                                        progress: resumes[entry.id]?.progressFraction
                                    )
                                }
                                .polarTrashItemVisibility(
                                    id: entry.id,
                                    flownIDs: trashHiddenFlownIDs,
                                    fadedIDs: trashFadedOtherIDs
                                )
                                .contextMenu {
                                    itemContextMenu(
                                        entry: entry,
                                        display: display,
                                        visibleIndex: idx,
                                        visibleCount: items.count,
                                        visibleItems: visible,
                                        playlist: playlist
                                    )
                                }
                            }
                        }
                    }
                }
            }
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, PolarSpacing.md)
        }
        .refreshable { await refreshDetail() }
    }

    private func listModeContent(
        playlist: PlaylistRecord,
        visible: [PlaylistEntry],
        items: [PlaylistEntry],
        watched: Set<String>,
        resumes: [String: Resume],
        hiddenByLimit: Int,
        hasMixedKinds: Bool,
        showFilterBar: Bool
    ) -> some View {
        let watchedCount = visible.filter { watched.contains($0.id) }.count

        return List {
            Section {
                if items.isEmpty {
                    emptyFilterState
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                } else {
                    ForEach(Array(items.enumerated()), id: \.element.id) { idx, entry in
                        let display = model.resolvedPlaylistDisplay(for: entry)
                        playlistListRow(
                            entry: entry,
                            display: display,
                            isWatched: watched.contains(entry.id),
                            resume: resumes[entry.id],
                            visibleIndex: idx,
                            visibleCount: items.count,
                            visibleItems: visible,
                            playlist: playlist
                        )
                        .polarGroupedRow()
                        .swipeActions(edge: .leading, allowsFullSwipe: true) {
                            if !isSelecting {
                                let saved = model.isSaved(entry.id)
                                Button {
                                    let nowSaved = model.toggleLibrary(card: display.asCard)
                                    feedbackCount += 1
                                    polarToast?.show(
                                        nowSaved
                                            ? PolarL10n.string("apple_library.toastAddedToMyList", defaultValue: "Added to My List")
                                            : PolarL10n.string("apple_library.toastRemovedFromMyList", defaultValue: "Removed from My List"),
                                        tone: .info
                                    )
                                } label: {
                                    Label(
                                        saved
                                            ? L10n.Common.remove
                                            : PolarL10n.string("apple_library.myList", defaultValue: "My List"),
                                        systemImage: saved ? "bookmark.slash" : "bookmark.fill"
                                    )
                                }
                                .tint(saved ? PolarColors.inkSecondary : polarAccent)
                            }
                        }
                    }
                    .onDelete(perform: isSelecting ? nil : { offsets in
                        let toRemove = offsets.map { items[$0] }
                        removeEntries(toRemove, from: playlist)
                    })
                    .onMove(perform: (!isSelecting && canReorder) ? { source, destination in
                        guard let fromVisible = source.first else { return }
                        let toVisible = destination > fromVisible ? destination - 1 : destination
                        moveVisibleEntry(from: fromVisible, to: toVisible, visibleItems: visible, playlist: playlist)
                    } : nil)
                }
            } header: {
                VStack(alignment: .leading, spacing: PolarSpacing.md) {
                    headerCard(playlist, visibleItems: visible, watchedCount: watchedCount)

                    if let errorMessage {
                        PlaylistErrorBanner(message: errorMessage) { self.errorMessage = nil }
                    }

                    if hiddenByLimit > 0 {
                        viewingLimitNotice(hiddenCount: hiddenByLimit)
                    }

                    if showFilterBar {
                        filterChipsBar(hasMixedKinds: hasMixedKinds)
                    }

                    if isFiltered && !items.isEmpty {
                        PolarGroupedSectionHeader(
                            PolarL10n.format(
                                "apple_library.filteredCountTitles",
                                defaultValue: "%1$lld of %2$lld titles",
                                Int64(items.count),
                                Int64(visible.count)
                            )
                        )
                        .padding(.top, 2)
                    }
                }
                .textCase(nil)
                .foregroundStyle(PolarColors.ink)
                .listRowInsets(EdgeInsets(top: 6, leading: 0, bottom: 14, trailing: 0))
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .environment(\.editMode, $editMode)
        .frame(maxWidth: isRegularWidth ? 820 : .infinity)
        .frame(maxWidth: .infinity)
        .refreshable { await refreshDetail() }
    }

    // MARK: - Toolbar

    @ToolbarContentBuilder
    private var playlistToolbar: some ToolbarContent {
        if let playlist {
            let visible = visibleItems(in: playlist)
            let hasMixedKinds = visible.contains { model.resolvedPlaylistDisplay(for: $0).kind == "movie" }
                && visible.contains { model.resolvedPlaylistDisplay(for: $0).kind == "series" }

            if isSelecting {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        exitSelectionMode()
                    } label: {
                        Text(L10n.Common.done)
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .keyboardShortcut(.escape, modifiers: [])
                }
            } else if editMode == .active {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        if reduceMotion {
                            editMode = .inactive
                        } else {
                            withAnimation(PolarMotion.quick) {
                                editMode = .inactive
                            }
                        }
                        feedbackCount += 1
                    } label: {
                        Text(L10n.Common.done)
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .keyboardShortcut(.escape, modifiers: [])
                }
            } else {
                if !visible.isEmpty {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button {
                            enterSelectionMode()
                        } label: {
                            Image(systemName: "checkmark.circle")
                                .font(.system(size: 16, weight: .medium))
                                .foregroundStyle(PolarColors.ink)
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .accessibilityLabel(PolarL10n.string("apple_library.selectItems", defaultValue: "Select Items"))
                    }

                    ToolbarItem(placement: .topBarTrailing) {
                        Button {
                            toggleViewMode()
                        } label: {
                            Image(systemName: viewMode == .grid ? "list.bullet" : "square.grid.2x2")
                                .font(.system(size: 16, weight: .medium))
                                .foregroundStyle(PolarColors.ink)
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .accessibilityLabel(
                            viewMode == .grid
                                ? PolarL10n.string("apple_library.viewAsList", defaultValue: "View as List")
                                : PolarL10n.string("apple_library.viewAsGrid", defaultValue: "View as Grid")
                        )
                    }
                }

                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        if !visible.isEmpty {
                            Button {
                                enterSelectionMode()
                            } label: {
                                Label(
                                    PolarL10n.string("apple_library.selectItems", defaultValue: "Select Items"),
                                    systemImage: "checkmark.circle"
                                )
                            }

                            if viewMode == .list, canReorder {
                                Button {
                                    if reduceMotion {
                                        editMode = .active
                                    } else {
                                        withAnimation(PolarMotion.quick) {
                                            editMode = .active
                                        }
                                    }
                                    feedbackCount += 1
                                } label: {
                                    Label(
                                        PolarL10n.string("apple_library.reorderItems", defaultValue: "Reorder Items"),
                                        systemImage: "arrow.up.arrow.down.square"
                                    )
                                }
                            }

                            Button {
                                toggleViewMode()
                            } label: {
                                Label(
                                    viewMode == .list
                                        ? PolarL10n.string("apple_library.viewAsGrid", defaultValue: "View as Grid")
                                        : PolarL10n.string("apple_library.viewAsList", defaultValue: "View as List"),
                                    systemImage: viewMode == .list ? "square.grid.2x2" : "list.bullet"
                                )
                            }
                        }

                        if visible.count > 1 {
                            Menu {
                                ForEach(SortOrder.allCases) { order in
                                    Button {
                                        sortOrder = order
                                        feedbackCount += 1
                                    } label: {
                                        if sortOrder == order {
                                            Label(order.label, systemImage: "checkmark")
                                        } else {
                                            Text(order.label)
                                        }
                                    }
                                }
                            } label: {
                                Label(
                                    PolarL10n.format("apple_library.sortCurrent", defaultValue: "Sort: %1$@", sortOrder.label),
                                    systemImage: "arrow.up.arrow.down"
                                )
                            }
                        }

                        if hasMixedKinds {
                            Menu {
                                ForEach(KindFilter.allCases) { kind in
                                    Button {
                                        kindFilter = kind
                                        feedbackCount += 1
                                    } label: {
                                        if kindFilter == kind {
                                            Label(kind.label, systemImage: "checkmark")
                                        } else {
                                            Text(kind.label)
                                        }
                                    }
                                }
                            } label: {
                                Label(
                                    PolarL10n.format("apple_library.filterCurrent", defaultValue: "Filter: %1$@", kindFilter.label),
                                    systemImage: "line.3.horizontal.decrease.circle"
                                )
                            }
                        }

                        if !model.library.isEmpty {
                            Divider()
                            Button {
                                addTitlesTarget = AddTitlesTarget(id: playlist.id, name: playlist.name)
                            } label: {
                                Label(
                                    PolarL10n.string("apple_library.addFromMyList", defaultValue: "Add from My List"),
                                    systemImage: "plus.circle"
                                )
                            }
                        }

                        Button {
                            renameText = playlist.name
                            showingRename = true
                        } label: {
                            Label(
                                PolarL10n.string("apple_library.renamePlaylist", defaultValue: "Rename Playlist"),
                                systemImage: "pencil"
                            )
                        }

                        if !visible.isEmpty {
                            ShareLink(item: playlistShareText(for: playlist, items: visible, model: model)) {
                                Label(
                                    PolarL10n.string("apple_library.shareList", defaultValue: "Share List"),
                                    systemImage: "square.and.arrow.up"
                                )
                            }
                        }

                        Divider()

                        Button(role: .destructive) {
                            confirmingDelete = true
                        } label: {
                            Label(
                                PolarL10n.string("apple_library.deletePlaylist", defaultValue: "Delete Playlist"),
                                systemImage: "trash"
                            )
                        }
                    } label: {
                        Image(systemName: "ellipsis")
                            .font(.system(size: 16, weight: .medium))
                            .foregroundStyle(PolarColors.ink)
                            .frame(minWidth: 44, minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .accessibilityLabel(PolarL10n.string("apple_library.playlistOptionsA11y", defaultValue: "Playlist Options"))
                }
            }
        }
    }

    // MARK: - Components

    private func headerCard(
        _ playlist: PlaylistRecord,
        visibleItems: [PlaylistEntry],
        watchedCount: Int
    ) -> some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.heroCard, style: .continuous)
        let completionFraction: Double = visibleItems.isEmpty
            ? 0
            : min(max(Double(watchedCount) / Double(visibleItems.count), 0), 1)

        return HStack(spacing: 14) {
            PlaylistCoverCollage(
                items: visibleItems,
                size: 76,
                cornerRadius: PolarRadii.card,
                model: model,
                resolvedPosters: PlaylistViewingLimitFilter.resolvedCoverPosters(
                    for: visibleItems,
                    model: model
                )
            )

            VStack(alignment: .leading, spacing: 5) {
                Text(playlist.name)
                    .polarText(.section)
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(2)

                HStack(spacing: 6) {
                    Text(playlistSummaryText(visibleItems))
                        .polarText(.caption)
                        .monospacedDigit()
                        .foregroundStyle(PolarColors.inkSecondary)

                    if watchedCount > 0 {
                        Text("·")
                            .polarText(.caption)
                            .foregroundStyle(PolarColors.inkTertiary)
                        Text(
                            PolarL10n.format(
                                "apple_library.countWatched",
                                defaultValue: "%1$lld watched",
                                Int64(watchedCount)
                            )
                        )
                        .polarText(.caption)
                        .monospacedDigit()
                        .foregroundStyle(PolarColors.inkSecondary)
                    }
                }

                if watchedCount > 0 {
                    GeometryReader { geo in
                        let width = max(0, geo.size.width)
                        ZStack(alignment: .leading) {
                            Capsule()
                                .fill(PolarColors.fill3)
                            Capsule()
                                .fill(polarAccent)
                                .frame(width: max(4, width * completionFraction))
                        }
                    }
                    .frame(height: 3.5)
                    .padding(.top, 3)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(
                        PolarL10n.format(
                            "apple_library.percentWatchedA11y",
                            defaultValue: "%1$lld percent watched",
                            Int64((completionFraction * 100).rounded())
                        )
                    )
                }
            }

            Spacer(minLength: 0)
        }
        .padding(14)
        .background(PolarColors.surface, in: shape)
        .overlay(shape.strokeBorder(PolarColors.hairline, lineWidth: 0.75))
    }

    private func viewingLimitNotice(hiddenCount: Int) -> some View {
        PolarNoticeCard(
            icon: "lock.shield",
            message: PolarL10n.format(
                "apple_library.viewingLimitHiddenFootnote",
                defaultValue: "%1$lld titles hidden — %2$@",
                Int64(hiddenCount),
                ViewingLimit.notice
            )
        )
    }

    private func filterChipsBar(hasMixedKinds: Bool) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: PolarSpacing.xs) {
                if hasMixedKinds {
                    ForEach(KindFilter.allCases) { kind in
                        PolarChip(kind.label, selected: kindFilter == kind) {
                            if reduceMotion {
                                kindFilter = kind
                            } else {
                                withAnimation(PolarMotion.quick) { kindFilter = kind }
                            }
                            feedbackCount += 1
                        }
                    }
                } else if kindFilter != .all {
                    PolarChip(selected: true) {
                        kindFilter = .all
                        feedbackCount += 1
                    } label: {
                        Text(kindFilter.label)
                        Image(systemName: "xmark")
                            .font(.polar(11, weight: .bold, relativeTo: .caption2))
                    }
                    .accessibilityLabel(
                        PolarL10n.format("apple_library.clearFilterA11y", defaultValue: "Clear %1$@ filter", kindFilter.label)
                    )
                }

                if sortOrder != .custom {
                    PolarChip(selected: true) {
                        sortOrder = .custom
                        feedbackCount += 1
                    } label: {
                        Image(systemName: "arrow.up.arrow.down")
                            .font(.polar(12, weight: .semibold, relativeTo: .caption))
                        Text(sortOrder.label)
                        Image(systemName: "xmark")
                            .font(.polar(11, weight: .bold, relativeTo: .caption2))
                    }
                    .accessibilityLabel(
                        PolarL10n.format("apple_library.clearSortA11y", defaultValue: "Clear %1$@ sort", sortOrder.label)
                    )
                }
            }
            .padding(.horizontal, 1)
            .padding(.vertical, 2)
        }
    }

    private func countSummaryRow(shown: Int, total: Int) -> some View {
        Text(
            PolarL10n.format(
                "apple_library.filteredCountTitles",
                defaultValue: "%1$lld of %2$lld titles",
                Int64(shown),
                Int64(total)
            )
        )
        .polarText(.caption)
        .monospacedDigit()
        .foregroundStyle(PolarColors.inkSecondary)
    }

    private func selectableGridPosterTile(
        entry: PlaylistEntry,
        card: Card,
        progress: Double?
    ) -> some View {
        let selected = selectedIDs.contains(entry.id)
        return Button {
            toggleSelection(entry.id)
        } label: {
            VStack(alignment: .leading, spacing: 6) {
                ZStack(alignment: .topTrailing) {
                    PosterCard(
                        card: card,
                        isSaved: model.isSaved(card.id),
                        showCaption: false,
                        progress: progress
                    )
                    .polarTrashSource(id: entry.id, active: isSelecting)
                    .scaleEffect(selected && !reduceMotion ? 0.94 : 1.0)
                    .animation(
                        reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.24),
                        value: selected
                    )

                    PolarSelectCheckBadge(selected: selected)
                        .padding(8)
                }

                if cardStyle.showTitles {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(card.name)
                            .font(.polar(12, weight: .semibold, relativeTo: .caption))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        if cardStyle.showDetails, let year = card.releaseInfo, !year.isEmpty {
                            Text(year)
                                .font(.polar(11, weight: .regular, relativeTo: .caption2).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                        }
                    }
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .polarTrashItemVisibility(
            id: entry.id,
            flownIDs: trashHiddenFlownIDs,
            fadedIDs: trashFadedOtherIDs
        )
        .accessibilityLabel(card.name)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func playlistListRow(
        entry: PlaylistEntry,
        display: ResolvedPlaylistItemDisplay,
        isWatched: Bool,
        resume: Resume?,
        visibleIndex: Int,
        visibleCount: Int,
        visibleItems: [PlaylistEntry],
        playlist: PlaylistRecord
    ) -> some View {
        let card = display.asCard
        let selected = selectedIDs.contains(entry.id)
        let rowBody = HStack(spacing: 12) {
            if isSelecting {
                PolarSelectCheckBadge(selected: selected)
            }

            PolarImage(url: display.poster, maxPixelSize: 200)
                .frame(width: 46, height: 69)
                .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                )
                .drawerArt(cornerRadius: PolarRadii.poster)
                .polarTrashSource(id: entry.id, active: isSelecting)
                .scaleEffect(isSelecting && selected && !reduceMotion ? 0.94 : 1.0)
                .animation(
                    reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.24),
                    value: selected
                )
                .polarTrashItemVisibility(
                    id: entry.id,
                    flownIDs: trashHiddenFlownIDs,
                    fadedIDs: trashFadedOtherIDs
                )

            VStack(alignment: .leading, spacing: 4) {
                let isTitleHydrating = !display.isHydrated && display.name == entry.id && isHydrating
                Group {
                    if isTitleHydrating {
                        PolarSkeleton(cornerRadius: 0, staggerIndex: visibleIndex)
                            .frame(width: 150, height: 15)
                            .transition(.opacity)
                    } else {
                        Text(display.name)
                            .polarText(.headline)
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(2)
                            .transition(.opacity)
                    }
                }
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: isTitleHydrating)

                HStack(spacing: 6) {
                    Text(display.kind == "series" ? L10n.Media.series : L10n.Media.movie)
                        .polarText(.caption)
                        .foregroundStyle(PolarColors.inkSecondary)

                    if isWatched {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.polar(11, weight: .semibold, relativeTo: .caption2))
                            .foregroundStyle(PolarColors.good)
                            .accessibilityLabel(PolarL10n.string("apple_library.watched", defaultValue: "Watched"))
                    } else if let progress = resume?.progressFraction, progress > 0 {
                        Text(
                            max(0, min(1, progress))
                                .formatted(.percent.precision(.fractionLength(0)).locale(PolarL10n.shared.locale))
                        )
                        .polarText(.caption)
                        .monospacedDigit()
                        .foregroundStyle(PolarColors.inkSecondary)
                    }

                    if model.isSaved(entry.id) {
                        Image(systemName: "bookmark.fill")
                            .font(.polar(10, weight: .semibold, relativeTo: .caption2))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .accessibilityLabel(PolarL10n.string("apple_library.inMyList", defaultValue: "In My List"))
                    }
                }
            }

            Spacer(minLength: 8)

            if editMode != .active && !isSelecting {
                Image(systemName: "chevron.forward")
                    .font(.polar(12, weight: .semibold, relativeTo: .caption))
                    .foregroundStyle(PolarColors.inkTertiary)
                    .accessibilityHidden(true)
            }
        }
        .frame(minHeight: 44)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)

        return Group {
            if isSelecting {
                Button {
                    toggleSelection(entry.id)
                } label: {
                    rowBody
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            } else if editMode == .active {
                rowBody
            } else {
                TitleDrawerButton(
                    card: card,
                    imageURL: display.poster,
                    cornerRadius: PolarRadii.poster
                ) {
                    rowBody
                }
                .contextMenu {
                    itemContextMenu(
                        entry: entry,
                        display: display,
                        visibleIndex: visibleIndex,
                        visibleCount: visibleCount,
                        visibleItems: visibleItems,
                        playlist: playlist
                    )
                }
            }
        }
    }

    @ViewBuilder
    private func itemContextMenu(
        entry: PlaylistEntry,
        display: ResolvedPlaylistItemDisplay,
        visibleIndex: Int,
        visibleCount: Int,
        visibleItems: [PlaylistEntry],
        playlist: PlaylistRecord
    ) -> some View {
        CardContextMenu(card: display.asCard, model: model)

        if canReorder && visibleCount > 1 {
            Divider()
            if visibleIndex > 0 {
                Button {
                    moveVisibleEntry(from: visibleIndex, to: visibleIndex - 1, visibleItems: visibleItems, playlist: playlist)
                } label: {
                    Label(PolarL10n.string("apple_library.moveUp", defaultValue: "Move Up"), systemImage: "arrow.up")
                }
            }
            if visibleIndex + 1 < visibleCount {
                Button {
                    moveVisibleEntry(from: visibleIndex, to: visibleIndex + 1, visibleItems: visibleItems, playlist: playlist)
                } label: {
                    Label(PolarL10n.string("apple_library.moveDown", defaultValue: "Move Down"), systemImage: "arrow.down")
                }
            }
        }

        Divider()

        Button {
            enterSelectionMode(initialID: entry.id)
        } label: {
            Label(
                PolarL10n.string("apple_library.selectItems", defaultValue: "Select Items"),
                systemImage: "checkmark.circle"
            )
        }

        Button(role: .destructive) {
            removeEntries([entry], from: playlist)
        } label: {
            Label(
                PolarL10n.string("apple_library.removeFromPlaylist", defaultValue: "Remove from Playlist"),
                systemImage: "minus.circle"
            )
        }
    }

    private var emptyFilterState: some View {
        PolarEmptyState(
            icon: "line.3.horizontal.decrease.circle",
            title: PolarL10n.string("apple_library.noMatchingTitlesTitle", defaultValue: "No Matching Titles"),
            message: PolarL10n.string(
                "apple_library.noMatchingTitlesMessage",
                defaultValue: "Try a different search or filter."
            ),
            compact: true,
            actionTitle: PolarL10n.string("apple_library.clearFilters", defaultValue: "Clear Filters")
        ) {
            searchQuery = ""
            kindFilter = .all
            sortOrder = .custom
        }
        .padding(.top, 12)
    }

    // MARK: - Selection & Trash Confirmation

    private func enterSelectionMode(initialID: String? = nil) {
        if editMode == .active {
            editMode = .inactive
        }
        if let initialID {
            selectedIDs = [initialID]
        } else {
            selectedIDs.removeAll()
        }
        isSelecting = true
        feedbackCount += 1
    }

    private func exitSelectionMode() {
        isSelecting = false
        selectedIDs.removeAll()
        trashHiddenFlownIDs.removeAll()
        trashFadedOtherIDs.removeAll()
        feedbackCount += 1
    }

    private func toggleSelection(_ id: String) {
        if selectedIDs.contains(id) {
            selectedIDs.remove(id)
        } else {
            selectedIDs.insert(id)
        }
        feedbackCount += 1
    }

    private func toggleSelectAll(itemIDs: [String]) {
        let allSelected = !itemIDs.isEmpty && itemIDs.allSatisfy { selectedIDs.contains($0) }
        if allSelected {
            selectedIDs.removeAll()
        } else {
            selectedIDs = Set(itemIDs)
        }
        feedbackCount += 1
    }

    private func launchRemoveTrashConfirmation(from displayed: [PlaylistEntry], in playlist: PlaylistRecord) {
        let targets = displayed.filter { selectedIDs.contains($0.id) }
        guard !targets.isEmpty else { return }
        let frames = trashFrameStore.frames
        let payloads: [PolarTrashCardPayload] = targets.map { entry in
            let display = model.resolvedPlaylistDisplay(for: entry)
            let urls = [display.poster].compactMap { $0 }.filter { !$0.isEmpty }
            return PolarTrashCardPayload(
                id: entry.id,
                title: display.name,
                posterURLs: urls,
                sourceRect: frames[entry.id] ?? .zero,
                cornerRadius: PolarRadii.poster,
                fallbackAspectRatio: 2.0 / 3.0
            )
        }
        let flown = PolarTrashCardPayload.selectFlownCards(from: payloads, maxCount: 3)
        let flownIDs = Set(flown.map(\.id))
        let allIDs = Set(targets.map(\.id))
        let fadedIDs = allIDs.subtracting(flownIDs)
        let count = targets.count

        trashHiddenFlownIDs = flownIDs
        trashFadedOtherIDs = fadedIDs

        trashRequest = PolarTrashConfirmationRequest(
            cards: flown,
            title: PolarL10n.string("apple_library.removeFromPlaylist", defaultValue: "Remove from Playlist"),
            body: PolarL10n.format(
                "apple_library.trashRemoveFromPlaylistBody",
                defaultValue: "%1$lld selected titles will be taken out of \"%2$@\".",
                Int64(count),
                playlist.name
            ),
            note: PolarL10n.string(
                "apple_library.trashRemoveFromPlaylistNote",
                defaultValue: "Taking a title out of a playlist doesn't take it out of My List or Watched."
            ),
            actionTitle: PolarL10n.format(
                "apple_library.removeTitlesCountAction",
                defaultValue: "Remove %1$lld Titles",
                Int64(count)
            ),
            onConfirm: {
                removeEntries(targets, from: playlist)
            },
            onFinished: { confirmed in
                trashRequest = nil
                trashHiddenFlownIDs.removeAll()
                trashFadedOtherIDs.removeAll()
                if confirmed {
                    selectedIDs.removeAll()
                    isSelecting = false
                }
            }
        )
    }

    // MARK: - Actions & Async Hydration

    private func toggleViewMode() {
        let next: DisplayMode = viewMode == .list ? .grid : .list
        if next != .list && editMode == .active {
            editMode = .inactive
        }
        if reduceMotion {
            storedViewMode = next.rawValue
        } else {
            withAnimation(PolarMotion.quick) {
                storedViewMode = next.rawValue
            }
        }
        feedbackCount += 1
    }

    private func syncHydrationAndViewingLimit() async {
        guard let playlist else { return }
        let entries = playlist.items
        let limit = viewingLimit

        let needsHydration = entries.contains { entry in
            let display = model.resolvedPlaylistDisplay(for: entry)
            return !display.isHydrated || display.poster == nil
        }

        if limit.isRestricted {
            let limitChanged = lastResolvedLimitKey != limit.cacheKey
            if limitChanged {
                allowedItemIDs = nil
            }
            isFilteringViewingLimit = (allowedItemIDs == nil)
            isHydrating = needsHydration
            let allowed = await PlaylistViewingLimitFilter.resolveAllowedIDs(
                for: entries,
                limit: limit,
                model: model
            )
            guard !Task.isCancelled else { return }
            allowedItemIDs = allowed
            lastResolvedLimitKey = limit.cacheKey
            isFilteringViewingLimit = false
            isHydrating = false
        } else {
            allowedItemIDs = nil
            lastResolvedLimitKey = limit.cacheKey
            isFilteringViewingLimit = false
            if needsHydration {
                isHydrating = true
                await model.hydratePlaylistItems(entries)
                guard !Task.isCancelled else { return }
                isHydrating = false
            }
        }
    }

    private func refreshDetail() async {
        if model.accountStatus.signedIn {
            await model.syncNow()
        }
        await syncHydrationAndViewingLimit()
    }

    private func moveVisibleEntry(
        from visibleFrom: Int,
        to visibleTo: Int,
        visibleItems: [PlaylistEntry],
        playlist: PlaylistRecord
    ) {
        guard visibleFrom != visibleTo,
              visibleFrom >= 0, visibleFrom < visibleItems.count,
              visibleTo >= 0, visibleTo < visibleItems.count else {
            return
        }
        let movedEntry = visibleItems[visibleFrom]
        let targetEntry = visibleItems[visibleTo]
        guard let rawFrom = playlist.items.firstIndex(where: { $0.id == movedEntry.id }),
              let rawTo = playlist.items.firstIndex(where: { $0.id == targetEntry.id }),
              rawFrom != rawTo else {
            return
        }
        do {
            try model.movePlaylistItem(playlistId: playlist.id, from: rawFrom, to: rawTo)
            errorMessage = nil
            feedbackCount += 1
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func removeEntries(_ entries: [PlaylistEntry], from playlist: PlaylistRecord) {
        guard !entries.isEmpty else { return }
        let snapshots: [RemovedPlaylistEntrySnapshot] = entries.compactMap { entry in
            guard let originalIndex = playlist.items.firstIndex(where: { $0.id == entry.id }) else {
                return nil
            }
            return RemovedPlaylistEntrySnapshot(
                display: model.resolvedPlaylistDisplay(for: entry),
                originalIndex: originalIndex
            )
        }
        guard !snapshots.isEmpty else { return }

        do {
            for snapshot in snapshots {
                try model.togglePlaylistMembership(playlistId: playlist.id, card: snapshot.display.asCard)
            }
            errorMessage = nil
            feedbackCount += 1

            let message: String
            if snapshots.count == 1, let first = snapshots.first {
                message = PolarL10n.format(
                    "apple_library.toastRemovedTitleFromPlaylist",
                    defaultValue: "Removed \"%1$@\" from %2$@",
                    first.display.name,
                    playlist.name
                )
            } else {
                message = PolarL10n.format(
                    "apple_library.toastRemovedCountFromPlaylist",
                    defaultValue: "Removed %1$lld titles from %2$@",
                    Int64(snapshots.count),
                    playlist.name
                )
            }

            let targetPlaylistId = playlist.id
            let capturedModel = model
            let capturedToast = polarToast
            polarToast?.showUndo(
                message,
                duration: 6.5,
                onUndo: {
                    Self.restoreRemovedEntries(
                        snapshots,
                        to: targetPlaylistId,
                        model: capturedModel,
                        toast: capturedToast
                    )
                }
            )
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    @MainActor
    private static func restoreRemovedEntries(
        _ snapshots: [RemovedPlaylistEntrySnapshot],
        to playlistId: String,
        model: AppModel,
        toast: PolarToastCenter?
    ) {
        let ordered = snapshots.sorted { $0.originalIndex < $1.originalIndex }
        do {
            for snapshot in ordered {
                guard let current = model.playlists.first(where: { $0.id == playlistId }) else { return }
                if !current.items.contains(where: { $0.id == snapshot.display.id }) {
                    try model.togglePlaylistMembership(playlistId: playlistId, card: snapshot.display.asCard)
                }
                if let updated = model.playlists.first(where: { $0.id == playlistId }),
                   let currentIdx = updated.items.firstIndex(where: { $0.id == snapshot.display.id }) {
                    let targetIdx = min(snapshot.originalIndex, max(0, updated.items.count - 1))
                    if currentIdx != targetIdx {
                        try model.movePlaylistItem(playlistId: playlistId, from: currentIdx, to: targetIdx)
                    }
                }
            }
        } catch {
            toast?.show(CoreDiagnostics.redact(error.localizedDescription), tone: .error)
        }
    }
}

// MARK: - Add from My List Sheet

/// Quick picker allowing users to add or remove titles from My List directly into a playlist.
private struct AddFromMyListSheet: View {
    let playlistId: String
    let playlistName: String
    @Bindable var model: AppModel

    @Environment(\.dismiss) private var dismiss
    @Environment(\.polarAccent) private var polarAccent
    @Environment(\.polarToast) private var polarToast

    @State private var query = ""
    @State private var errorMessage: String?
    @State private var feedbackCount = 0
    @State private var allowedIDs: Set<String>?
    @State private var lastResolvedLimitKey = ""

    private struct FilterKey: Hashable {
        let itemIDs: [String]
        let viewingLimitKey: String
    }

    private var viewingLimit: ViewingLimit {
        ViewingLimit.active(for: model)
    }

    private var filterKey: FilterKey {
        FilterKey(
            itemIDs: model.library.map(\.id),
            viewingLimitKey: viewingLimit.cacheKey
        )
    }

    private var memberIDs: Set<String> {
        let items = model.playlists.first(where: { $0.id == playlistId })?.items ?? []
        return Set(items.map(\.id))
    }

    private var visibleLibrary: [SavedTitle] {
        guard viewingLimit.isRestricted else { return model.library }
        if let allowedIDs, lastResolvedLimitKey == viewingLimit.cacheKey {
            return model.library.filter { allowedIDs.contains($0.id) }
        }
        return PlaylistViewingLimitFilter.cachedAllowedSavedTitles(model.library, limit: viewingLimit)
    }

    private var filteredLibrary: [SavedTitle] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return visibleLibrary }
        return visibleLibrary.filter { $0.name.localizedStandardContains(trimmed) }
    }

    var body: some View {
        let visible = visibleLibrary
        let displayed = filteredLibrary
        let hiddenByLimit = max(0, model.library.count - visible.count)
        let isSearching = !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty

        NavigationStack {
            List {
                if let errorMessage {
                    Section {
                        PlaylistErrorBanner(message: errorMessage) { self.errorMessage = nil }
                            .listRowInsets(EdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0))
                            .listRowBackground(Color.clear)
                            .listRowSeparator(.hidden)
                    }
                }

                if hiddenByLimit > 0 {
                    Section {
                        PolarNoticeCard(
                            icon: "lock.shield",
                            message: PolarL10n.format(
                                "apple_library.viewingLimitHiddenFootnote",
                                defaultValue: "%1$lld titles hidden — %2$@",
                                Int64(hiddenByLimit),
                                ViewingLimit.notice
                            )
                        )
                        .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                    }
                }

                if displayed.isEmpty {
                    Section {
                        PolarEmptyState(
                            icon: "bookmark",
                            title: isSearching
                                ? PolarL10n.string("apple_library.noMatchingTitlesTitle", defaultValue: "No Matching Titles")
                                : PolarL10n.string("apple_library.myListEmptyTitle", defaultValue: "My List Is Empty"),
                            message: isSearching
                                ? PolarL10n.string("apple_library.tryAnotherSearchTerm", defaultValue: "Try another search term.")
                                : (
                                    hiddenByLimit > 0
                                        ? ViewingLimit.notice
                                        : PolarL10n.string(
                                            "apple_library.saveToMyListFirst",
                                            defaultValue: "Save movies and series to My List first."
                                        )
                                ),
                            compact: true
                        )
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                    }
                } else {
                    Section {
                        ForEach(displayed, id: \.id) { saved in
                            let included = memberIDs.contains(saved.id)
                            let kindLabel = saved.kind == "series" ? L10n.Media.series : L10n.Media.movie
                            Button {
                                do {
                                    try model.togglePlaylistMembership(playlistId: playlistId, card: saved.asCard)
                                    errorMessage = nil
                                    feedbackCount += 1
                                } catch {
                                    errorMessage = CoreDiagnostics.redact(error.localizedDescription)
                                }
                            } label: {
                                HStack(spacing: 12) {
                                    PolarImage(url: saved.poster, maxPixelSize: 160)
                                        .frame(width: 36, height: 54)
                                        .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                                        .overlay(
                                            RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                                                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                                        )
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(saved.name)
                                            .polarText(.headline)
                                            .foregroundStyle(PolarColors.ink)
                                            .lineLimit(1)
                                        Text(kindLabel)
                                            .polarText(.caption)
                                            .foregroundStyle(PolarColors.inkSecondary)
                                    }
                                    Spacer(minLength: 8)
                                    Image(systemName: included ? "checkmark.circle.fill" : "plus.circle")
                                        .font(.polar(20, weight: .medium, relativeTo: .title3))
                                        .foregroundStyle(included ? polarAccent : PolarColors.inkSecondary)
                                }
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                            }
                            .polarGroupedRow()
                            .accessibilityLabel("\(saved.name), \(kindLabel)")
                            .accessibilityAddTraits(included ? .isSelected : [])
                        }
                    } header: {
                        if isSearching {
                            PolarGroupedSectionHeader(
                                PolarL10n.format(
                                    "apple_library.filteredCountTitles",
                                    defaultValue: "%1$lld of %2$lld titles",
                                    Int64(displayed.count),
                                    Int64(visible.count)
                                )
                            )
                        } else {
                            PolarGroupedSectionHeader(PolarL10n.string("apple_library.myList", defaultValue: "My List"))
                        }
                    }
                }
            }
            .listStyle(.insetGrouped)
            .polarGroupedList()
            .scrollDismissesKeyboard(.interactively)
            .searchable(
                text: $query,
                placement: .navigationBarDrawer(displayMode: .automatic),
                prompt: PolarL10n.string("apple_library.searchMyListPrompt", defaultValue: "Search My List")
            )
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .navigationTitle(
                PolarL10n.format("apple_library.addToNamedTitle", defaultValue: "Add to %1$@", playlistName)
            )
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(L10n.Common.done) { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
            .task(id: filterKey) {
                let limit = viewingLimit
                if limit.isRestricted {
                    let allowed = await PlaylistViewingLimitFilter.resolveAllowedIDs(
                        for: model.library,
                        limit: limit,
                        model: model
                    )
                    guard !Task.isCancelled else { return }
                    allowedIDs = allowed
                    lastResolvedLimitKey = limit.cacheKey
                } else {
                    allowedIDs = nil
                    lastResolvedLimitKey = limit.cacheKey
                }
            }
        }
        .overlay {
            if let polarToast {
                PolarToastOverlay(center: polarToast, bottomClearance: 12)
            }
        }
        .polarPreferences(model.appearancePreferences)
        .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
        .tint(PolarColors.ink)
    }
}

// MARK: - Playlist Picker Sheet

/// Checklist sheet to add/remove a `Card` across all playlists or create/manage playlists inline.
struct PlaylistPickerSheet: View {
    let card: Card
    @Bindable var model: AppModel

    @Environment(\.dismiss) private var dismiss
    @Environment(\.polarAccent) private var polarAccent
    @Environment(\.polarToast) private var polarToast

    @State private var newPlaylistName = ""
    @State private var searchQuery = ""
    @State private var renamingPlaylist: PlaylistRecord?
    @State private var renameText = ""
    @State private var deletingPlaylist: PlaylistRecord?
    @State private var errorMessage: String?
    @State private var feedbackCount = 0
    @State private var allowedItemIDs: Set<String>?
    @State private var lastResolvedLimitKey = ""

    private static let maxPlaylists = 100

    private struct PickerSyncKey: Hashable {
        let signature: [String]
        let viewingLimitKey: String
    }

    private var viewingLimit: ViewingLimit {
        ViewingLimit.active(for: model)
    }

    private var syncKey: PickerSyncKey {
        PickerSyncKey(
            signature: model.playlists.map { "\($0.id):\($0.updatedAt):\($0.items.count)" },
            viewingLimitKey: viewingLimit.cacheKey
        )
    }

    private var trimmedNewName: String {
        String(newPlaylistName.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
    }

    private func visibleItems(in playlist: PlaylistRecord) -> [PlaylistEntry] {
        guard viewingLimit.isRestricted else { return playlist.items }
        if let allowedItemIDs, lastResolvedLimitKey == viewingLimit.cacheKey {
            return playlist.items.filter { allowedItemIDs.contains($0.id) }
        }
        return PlaylistViewingLimitFilter.cachedAllowedEntries(playlist.items, limit: viewingLimit)
    }

    private var filteredPlaylists: [PlaylistRecord] {
        let trimmed = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return model.playlists }
        return model.playlists.filter { playlist in
            if playlist.name.localizedStandardContains(trimmed) {
                return true
            }
            return visibleItems(in: playlist).contains { entry in
                let display = model.resolvedPlaylistDisplay(for: entry)
                return display.name.localizedStandardContains(trimmed)
                    || entry.id.localizedStandardContains(trimmed)
            }
        }
    }

    var body: some View {
        let displayedPlaylists = filteredPlaylists
        let isSearching = !searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty

        NavigationStack {
            List {
                Section {
                    HStack(spacing: 12) {
                        PolarImage(url: card.poster ?? card.background, maxPixelSize: 160)
                            .frame(width: 40, height: 60)
                            .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                            )
                        VStack(alignment: .leading, spacing: 2) {
                            Text(card.name)
                                .polarText(.headline)
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(2)
                            Text(card.kind == "series" ? L10n.Media.series : L10n.Media.movie)
                                .polarText(.caption)
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }
                    .frame(minHeight: 44)
                }
                .polarGroupedRow()

                Section {
                    HStack(spacing: 10) {
                        TextField(
                            PolarL10n.string("apple_library.createPlaylistPlaceholder", defaultValue: "Create playlist…"),
                            text: $newPlaylistName
                        )
                        .polarText(.body)
                        .submitLabel(.done)
                        .onSubmit(createNewPlaylist)
                        .disabled(model.playlists.count >= Self.maxPlaylists)
                        if !newPlaylistName.isEmpty {
                            Text("\(PolarL10n.shared.formatNumber(trimmedNewName.count))/\(PolarL10n.shared.formatNumber(60))")
                                .polarText(.caption)
                                .monospacedDigit()
                                .foregroundStyle(
                                    trimmedNewName.count >= 60 ? PolarColors.warning : PolarColors.inkTertiary
                                )
                        }
                        Button(PolarL10n.string("apple_library.create", defaultValue: "Create"), action: createNewPlaylist)
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .frame(minHeight: 44)
                            .disabled(trimmedNewName.isEmpty || model.playlists.count >= Self.maxPlaylists)
                    }
                    if model.playlists.count >= Self.maxPlaylists {
                        Text(
                            PolarL10n.format(
                                "apple_library.maxPlaylistsReached",
                                defaultValue: "You've reached the maximum of %1$lld playlists.",
                                Int64(Self.maxPlaylists)
                            )
                        )
                        .polarText(.caption)
                        .foregroundStyle(PolarColors.inkSecondary)
                    }
                    if let errorMessage {
                        PlaylistErrorBanner(message: errorMessage) { self.errorMessage = nil }
                    }
                } header: {
                    PolarGroupedSectionHeader(L10n.Library.newPlaylist)
                }
                .polarGroupedRow()

                Section {
                    if model.playlists.isEmpty {
                        Text(
                            PolarL10n.string(
                                "apple_library.noPlaylistsCreateAbove",
                                defaultValue: "No playlists yet — create one above."
                            )
                        )
                        .polarText(.body)
                        .foregroundStyle(PolarColors.inkSecondary)
                    } else if displayedPlaylists.isEmpty {
                        Text(
                            PolarL10n.format(
                                "apple_library.noPlaylistsMatchQuery",
                                defaultValue: "No playlists match \"%1$@\".",
                                searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
                            )
                        )
                        .polarText(.body)
                        .foregroundStyle(PolarColors.inkSecondary)
                    } else {
                        ForEach(displayedPlaylists, id: \.id) { list in
                            let visible = visibleItems(in: list)
                            let included = list.items.contains(where: { $0.id == card.id })
                            Button {
                                do {
                                    try model.togglePlaylistMembership(playlistId: list.id, card: card)
                                    errorMessage = nil
                                    feedbackCount += 1
                                } catch {
                                    errorMessage = CoreDiagnostics.redact(error.localizedDescription)
                                }
                            } label: {
                                HStack(spacing: 12) {
                                    PlaylistCoverCollage(
                                        items: visible,
                                        size: 42,
                                        cornerRadius: 8,
                                        model: model,
                                        resolvedPosters: PlaylistViewingLimitFilter.resolvedCoverPosters(
                                            for: visible,
                                            model: model
                                        )
                                    )
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(list.name)
                                            .polarText(.headline)
                                            .foregroundStyle(PolarColors.ink)
                                            .lineLimit(1)
                                        Text(playlistSummaryText(visible))
                                            .polarText(.caption)
                                            .monospacedDigit()
                                            .foregroundStyle(PolarColors.inkSecondary)
                                    }
                                    Spacer(minLength: 8)
                                    Image(systemName: included ? "checkmark.circle.fill" : "circle")
                                        .font(.polar(20, weight: .medium, relativeTo: .title3))
                                        .foregroundStyle(included ? polarAccent : PolarColors.inkSecondary)
                                }
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                            }
                            .accessibilityLabel("\(list.name), \(playlistSummaryText(visible))")
                            .accessibilityAddTraits(included ? .isSelected : [])
                            .contextMenu {
                                Button {
                                    renameText = list.name
                                    renamingPlaylist = list
                                } label: {
                                    Label(
                                        PolarL10n.string("apple_library.renamePlaylist", defaultValue: "Rename Playlist"),
                                        systemImage: "pencil"
                                    )
                                }
                                if !visible.isEmpty {
                                    ShareLink(item: playlistShareText(for: list, items: visible, model: model)) {
                                        Label(
                                            PolarL10n.string("apple_library.shareList", defaultValue: "Share List"),
                                            systemImage: "square.and.arrow.up"
                                        )
                                    }
                                }
                                Divider()
                                Button(role: .destructive) {
                                    deletingPlaylist = list
                                } label: {
                                    Label(
                                        PolarL10n.string("apple_library.deletePlaylist", defaultValue: "Delete Playlist"),
                                        systemImage: "trash"
                                    )
                                }
                            }
                            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                                Button(role: .destructive) {
                                    deletingPlaylist = list
                                } label: {
                                    Label(L10n.Common.delete, systemImage: "trash")
                                }
                                Button {
                                    renameText = list.name
                                    renamingPlaylist = list
                                } label: {
                                    Label(
                                        PolarL10n.string("apple_library.rename", defaultValue: "Rename"),
                                        systemImage: "pencil"
                                    )
                                }
                                .tint(PolarColors.inkSecondary)
                            }
                        }
                    }
                } header: {
                    if isSearching {
                        PolarGroupedSectionHeader(
                            PolarL10n.format(
                                "apple_library.yourPlaylistsFiltered",
                                defaultValue: "Your Playlists (%1$lld of %2$lld)",
                                Int64(displayedPlaylists.count),
                                Int64(model.playlists.count)
                            )
                        )
                    } else {
                        PolarGroupedSectionHeader(
                            PolarL10n.string("apple_library.yourPlaylists", defaultValue: "Your Playlists")
                        )
                    }
                }
                .polarGroupedRow()
            }
            .listStyle(.insetGrouped)
            .polarGroupedList()
            .scrollDismissesKeyboard(.interactively)
            .searchable(
                text: $searchQuery,
                placement: .navigationBarDrawer(displayMode: .automatic),
                prompt: PolarL10n.string("apple_library.searchPlaylistsPrompt", defaultValue: "Search playlists or titles")
            )
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .navigationTitle(PolarL10n.string("apple_library.addToPlaylist", defaultValue: "Add to Playlist"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(L10n.Common.done) { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
            .task(id: syncKey) {
                await hydrateAndFilter()
            }
            .alert(
                PolarL10n.string("apple_library.renamePlaylist", defaultValue: "Rename Playlist"),
                isPresented: Binding(
                    get: { renamingPlaylist != nil },
                    set: { if !$0 { renamingPlaylist = nil } }
                )
            ) {
                TextField(
                    PolarL10n.string("apple_library.playlistNamePlaceholder", defaultValue: "Playlist Name"),
                    text: $renameText
                )
                Button(L10n.Common.save) {
                    commitRename()
                }
                Button(L10n.Common.cancel, role: .cancel) { renamingPlaylist = nil }
            } message: {
                Text(
                    PolarL10n.string(
                        "apple_library.playlistRenameMaxLengthMessage",
                        defaultValue: "Choose a new name (up to 60 characters)."
                    )
                )
            }
            .confirmationDialog(
                PolarL10n.format(
                    "apple_library.deleteNamedConfirmTitle",
                    defaultValue: "Delete \"%1$@\"?",
                    deletingPlaylist?.name ?? PolarL10n.string("apple_library.playlistSingular", defaultValue: "Playlist")
                ),
                isPresented: Binding(
                    get: { deletingPlaylist != nil },
                    set: { if !$0 { deletingPlaylist = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button(
                    PolarL10n.string("apple_library.deletePlaylist", defaultValue: "Delete Playlist"),
                    role: .destructive
                ) {
                    commitDelete()
                }
                Button(L10n.Common.cancel, role: .cancel) { deletingPlaylist = nil }
            } message: {
                Text(
                    PolarL10n.string(
                        "apple_library.deletePlaylistNote",
                        defaultValue: "Deleting a playlist doesn't remove its titles from My List or Watched."
                    )
                )
            }
        }
        .overlay {
            if let polarToast {
                PolarToastOverlay(center: polarToast, bottomClearance: 12)
            }
        }
        .polarPreferences(model.appearancePreferences)
        .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
        .tint(PolarColors.ink)
    }

    private func hydrateAndFilter() async {
        await model.hydrateAllPlaylists()
        guard !Task.isCancelled else { return }
        let limit = viewingLimit
        if limit.isRestricted {
            let allEntries = model.playlists.flatMap(\.items)
            let allowed = await PlaylistViewingLimitFilter.resolveAllowedIDs(
                for: allEntries,
                limit: limit,
                model: model
            )
            guard !Task.isCancelled else { return }
            allowedItemIDs = allowed
            lastResolvedLimitKey = limit.cacheKey
        } else {
            allowedItemIDs = nil
            lastResolvedLimitKey = limit.cacheKey
        }
    }

    private func createNewPlaylist() {
        let name = trimmedNewName
        guard !name.isEmpty, model.playlists.count < Self.maxPlaylists else { return }
        do {
            _ = try model.createPlaylist(name: name, firstCard: card)
            newPlaylistName = ""
            errorMessage = nil
            feedbackCount += 1
            polarToast?.show(
                PolarL10n.format("apple_library.toastCreatedNamed", defaultValue: "Created \"%1$@\"", name),
                tone: .success
            )
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func commitRename() {
        guard let target = renamingPlaylist else { return }
        let trimmed = String(renameText.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
        renamingPlaylist = nil
        guard !trimmed.isEmpty else { return }
        do {
            try model.renamePlaylist(id: target.id, name: trimmed)
            errorMessage = nil
            feedbackCount += 1
            polarToast?.show(
                PolarL10n.format("apple_library.toastRenamedNamed", defaultValue: "Renamed to \"%1$@\"", trimmed),
                tone: .success
            )
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func commitDelete() {
        guard let target = deletingPlaylist else { return }
        deletingPlaylist = nil
        do {
            try model.deletePlaylist(id: target.id)
            errorMessage = nil
            feedbackCount += 1
            polarToast?.show(
                PolarL10n.format("apple_library.toastDeletedNamed", defaultValue: "Deleted \"%1$@\"", target.name),
                tone: .info
            )
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }
}
