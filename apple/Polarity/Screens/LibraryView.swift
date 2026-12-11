import AVFoundation
import Network
import Observation
import PolarFFI
import PolarKit
import SwiftUI
import UIKit

/// Full Library ("My Polarity") screen with Watch Stats, Downloads summary & Show/Season grouping,
/// My List, Watching, Watched, Playlists (Grid & List), Local Files with cached video thumbnails,
/// Viewing Limit enforcement, Undo toasts, search/filtering/sorting, bottom glass batch bar,
/// offline guidance, and iPad adaptive layout + keyboard shortcuts.
struct LibraryView: View {
    @Bindable var model: AppModel
    @State private var section: LibrarySection = .saved
    @State private var sectionEdge: Edge = .trailing
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarAccentHex) private var accentHex
    @Environment(\.polarToast) private var polarToast
    @Environment(\.polarWatchedThreshold) private var watchedThreshold
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass

    // Search, filter, sort & layout
    @State private var searchQuery = ""
    @State private var kindFilter: KindFilter = .all
    @State private var downloadFilter: DownloadFilter = .all
    @State private var sortOrder: LibrarySort = .recent
    @State private var displayMode: DisplayMode = .grid

    // Viewing limits cache
    @State private var blockedTitleIDs: Set<String> = []
    @State private var resolvedViewingLimitKey = "none"

    // Selection / batch mode & trash-throw confirmation
    @State private var isSelecting = false
    @State private var selectedIDs: Set<String> = []
    @State private var trashFrameStore = PolarTrashFrameStore()
    @State private var trashHiddenFlownIDs: Set<String> = []
    @State private var trashFadedOtherIDs: Set<String> = []
    @State private var trashRequest: PolarTrashConfirmationRequest?

    // Watch Stats & Offline state
    @State private var showingWatchStats = false
    @State private var networkMonitor = LibraryNetworkMonitor()

    // Playlists state
    @State private var showingNewPlaylist = false
    @State private var newPlaylistName = ""
    @State private var pendingBatchPlaylistCards: [Card] = []
    @State private var renamingPlaylist: PlaylistRecord?
    @State private var renamePlaylistText = ""
    @State private var playlistToDelete: PlaylistRecord?
    @State private var playlistPickerTarget: CardSheetTarget?
    @State private var playlistError: String?

    // Navigation & downloads state
    @State private var showingCalendar = false
    @State private var downloadToDelete: OfflineDownload?
    @State private var downloadGroupToDelete: DownloadTitleGroup?
    @State private var confirmingDeleteWatchedDownloads = false
    @State private var collapsedDownloadShowIDs: Set<String> = []
    @State private var focusedDownloadMetaID: String?
    @State private var freeDeviceBytes: Int64?

    // Local files & playback state
    @State private var showingFileImporter = false
    @State private var localFileToRemove: LocalMediaFile?
    @State private var confirmingClearLocalFiles = false
    @State private var localFileToRename: LocalMediaFile?
    @State private var renameLocalFileText = ""
    @State private var activePlayback: PlaybackSessionRequest?
    @State private var activeSecurityStop: (() -> Void)?
    @State private var localFileError: String?

    // Haptics
    @State private var feedbackCount = 0

    // Cached filtered/sorted slices & watch stats (recomputed outside `body` via `.onChange`)
    @State private var derived = LibraryDerivedState()
    @State private var initialDerivedBootstrap = LibraryDerivedBootstrap()

    enum LibrarySection: String, CaseIterable, Identifiable {
        case saved = "My List"
        case watching = "Watching"
        case history = "Watched"
        case playlists = "Playlists"
        case downloads = "Downloads"
        case localFiles = "Local Files"

        var id: String { rawValue }

        var title: String {
            switch self {
            case .saved: PolarL10n.string("apple_library.myList", defaultValue: "My List")
            case .watching: PolarL10n.string("apple_library.watching", defaultValue: "Watching")
            case .history: PolarL10n.string("apple_library.watched", defaultValue: "Watched")
            case .playlists: L10n.Library.playlists
            case .downloads: L10n.Library.downloads
            case .localFiles: PolarL10n.string("apple_library.localFiles", defaultValue: "Local Files")
            }
        }

        static func from(pendingValue: String) -> LibrarySection? {
            if let exact = LibrarySection(rawValue: pendingValue) {
                return exact
            }
            switch pendingValue.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
            case "saved", "my list", "mylist", "watchlist": return .saved
            case "watching", "continue watching": return .watching
            case "history", "watched": return .history
            case "playlists": return .playlists
            case "downloads": return .downloads
            case "local files", "localfiles": return .localFiles
            default: return nil
            }
        }
    }

    private enum KindFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case movie = "Movies"
        case series = "Series"
        var id: String { rawValue }

        var label: String {
            switch self {
            case .all: PolarL10n.string("apple_library.filterAll", defaultValue: "All")
            case .movie: L10n.Nav.movies
            case .series: L10n.Nav.series
            }
        }
    }

    private enum DownloadFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case movies = "Movies"
        case series = "Series"
        case active = "Active"
        var id: String { rawValue }

        var label: String {
            switch self {
            case .all: PolarL10n.string("apple_library.filterAll", defaultValue: "All")
            case .movies: L10n.Nav.movies
            case .series: L10n.Nav.series
            case .active: PolarL10n.string("apple_library.downloadFilterActive", defaultValue: "Active")
            }
        }
    }

    private enum LibrarySort: String, CaseIterable, Identifiable {
        case recent = "Most Recent"
        case titleAsc = "Title A–Z"
        case titleDesc = "Title Z–A"
        case sizeDesc = "Largest First"

        var id: String { rawValue }

        var label: String {
            switch self {
            case .recent: PolarL10n.string("apple_library.sortMostRecent", defaultValue: "Most Recent")
            case .titleAsc: PolarL10n.string("apple_library.sortTitleAsc", defaultValue: "Title A–Z")
            case .titleDesc: PolarL10n.string("apple_library.sortTitleDesc", defaultValue: "Title Z–A")
            case .sizeDesc: PolarL10n.string("apple_library.sortLargestFirst", defaultValue: "Largest First")
            }
        }
    }

    private enum DisplayMode: String {
        case grid
        case list
    }

    private struct CardSheetTarget: Identifiable {
        let card: Card
        var id: String { card.id }
    }

    private struct DownloadSeasonGroup: Identifiable {
        let season: UInt32?
        let episodes: [OfflineDownload]
        var id: String { season.map { "s\($0)" } ?? "specials" }
        var label: String {
            if let season {
                return season == 0 ? L10n.Media.specials : L10n.Media.seasonNumber(season: Int(season))
            }
            return L10n.Detail.episodes
        }
    }

    private struct DownloadTitleGroup: Identifiable {
        let metaId: String
        let kind: String
        let name: String
        let poster: String?
        let background: String?
        let items: [OfflineDownload]
        let seasons: [DownloadSeasonGroup]
        let totalBytes: Int64
        let latestAddedAt: UInt64
        let watchedCount: Int

        var id: String { metaId }
        var isGroupedSeries: Bool { kind == "series" || items.count > 1 }
        var primaryCard: Card {
            items.first?.asCard ?? Card(
                id: metaId,
                kind: kind,
                name: name,
                poster: poster,
                background: background,
                logo: nil,
                releaseInfo: nil,
                rating: nil
            )
        }
    }

    private struct DownloadStorageSegment: Identifiable {
        let id: String
        let metaId: String?
        let name: String
        let bytes: Int64
        let share: Double
        let itemCount: Int
        let isOther: Bool
    }

    // MARK: - Layout & Filtering Computations

    private var isRegularWidth: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var horizontalGutter: CGFloat {
        isRegularWidth ? 26 : PolarSpacing.md
    }

    private var maxListWidth: CGFloat {
        isRegularWidth ? 820 : .infinity
    }

    /// Adaptive poster columns: min 140pt on iPad `.regular`, compact sized from cardStyle (min 104pt).
    private var posterColumns: [GridItem] {
        let minWidth: CGFloat = isRegularWidth
            ? max(140, cardStyle.posterWidth)
            : max(104, cardStyle.posterWidth - 2)
        let spacing: CGFloat = isRegularWidth ? 16 : 12
        return [GridItem(.adaptive(minimum: minWidth, maximum: minWidth * 1.45), spacing: spacing)]
    }

    private var landscapeColumns: [GridItem] {
        let minWidth: CGFloat = isRegularWidth ? 280 : 260
        let spacing: CGFloat = isRegularWidth ? 16 : 14
        return [GridItem(.adaptive(minimum: minWidth, maximum: 420), spacing: spacing)]
    }

    private var playlistGridColumns: [GridItem] {
        let minWidth: CGFloat = isRegularWidth ? 164 : 148
        let spacing: CGFloat = isRegularWidth ? 16 : 12
        return [GridItem(.adaptive(minimum: minWidth, maximum: 220), spacing: spacing)]
    }

    private var viewingLimit: ViewingLimit {
        ViewingLimit.active(for: model)
    }

    private var isAwaitingViewingFilter: Bool {
        viewingLimit.isRestricted && resolvedViewingLimitKey != viewingLimit.cacheKey
    }

    private var viewingLimitTaskKey: String {
        var hasher = Hasher()
        hasher.combine(viewingLimit.cacheKey)
        hasher.combine(model.library.count)
        for item in model.library { hasher.combine(item.id) }
        hasher.combine(model.continueWatching.count)
        for item in model.continueWatching { hasher.combine(item.metaId) }
        hasher.combine(model.watchHistory.count)
        for item in model.watchHistory { hasher.combine(item.metaId) }
        hasher.combine(model.downloads.count)
        for item in model.downloads { hasher.combine(item.metaId) }
        hasher.combine(model.playlists.count)
        for list in model.playlists {
            for entry in list.items { hasher.combine(entry.id) }
        }
        return "\(viewingLimit.cacheKey):\(hasher.finalize())"
    }

    private func isAllowedByViewingLimit(metaId: String) -> Bool {
        let limit = viewingLimit
        guard limit.isRestricted else { return true }
        if blockedTitleIDs.contains(metaId) { return false }
        if let cached = ViewingLimitCertificationResolver.shared.cachedCertification(for: metaId) {
            return limit.isAllowed(certification: cached)
        }
        if resolvedViewingLimitKey != limit.cacheKey {
            return false
        }
        return !limit.hideUnrated
    }

    private struct ViewingGateKey: Equatable {
        let cacheKey: String
        let resolvedKey: String
        let blockedIDs: Set<String>
    }

    private struct SavedDerivedKey: Equatable {
        let libraryRevision: Int
        let gate: ViewingGateKey
        let query: String
        let kind: KindFilter
        let sort: LibrarySort
    }

    private struct ResumeDerivedKey: Equatable {
        let revision: Int
        let gate: ViewingGateKey
        let query: String
        let kind: KindFilter
        let sort: LibrarySort
    }

    private struct DownloadsDerivedKey: Equatable {
        let downloadsRevision: Int
        let downloadProgressRevision: Int
        let watchedThreshold: Int
        let displayLanguage: String
        let gate: ViewingGateKey
        let query: String
        let filter: DownloadFilter
        let sort: LibrarySort
    }

    private struct PlaylistsDerivedKey: Equatable {
        let playlistsRevision: Int
        let hydratedMetaRevision: Int
        let libraryRevision: Int
        let watchingRevision: Int
        let historyRevision: Int
        let gate: ViewingGateKey
        let query: String
        let sort: LibrarySort
    }

    private struct LocalFilesDerivedKey: Equatable {
        let files: [LocalMediaFile]
        let gate: ViewingGateKey
        let query: String
        let sort: LibrarySort
    }

    private struct WatchStatsDerivedKey: Equatable {
        let historyRevision: Int
        let watchingRevision: Int
        let libraryRevision: Int
        let downloadProgressRevision: Int
        let downloadsRevision: Int
        let watchedThreshold: Int
        let displayLanguage: String
        let gate: ViewingGateKey
    }

    private struct LibraryDerivedState {
        var isReady = false
        var viewingAllowedLibrary: [SavedTitle] = []
        var viewingAllowedWatching: [Resume] = []
        var viewingAllowedHistory: [Resume] = []
        var viewingAllowedDownloads: [OfflineDownload] = []
        var viewingAllowedLocalFiles: [LocalMediaFile] = []
        var inProgressQueueDownloads: [OfflineDownload] = []
        var watchedCompletedDownloads: [OfflineDownload] = []
        var watchedDownloadReclaimableBytes: Int64 = 0
        var filteredSaved: [SavedTitle] = []
        var filteredWatching: [Resume] = []
        var filteredHistory: [Resume] = []
        var filteredPlaylists: [PlaylistRecord] = []
        var filteredDownloads: [OfflineDownload] = []
        var inProgressFilteredDownloads: [OfflineDownload] = []
        var completedFilteredDownloads: [OfflineDownload] = []
        var completedDownloadGroups: [DownloadTitleGroup] = []
        var downloadStorageSegments: [DownloadStorageSegment] = []
        var filteredLocalFiles: [LocalMediaFile] = []
        var savedSelectableIDs: [String] = []
        var watchingSelectableIDs: [String] = []
        var historySelectableIDs: [String] = []
        var playlistsSelectableIDs: [String] = []
        var downloadsSelectableIDs: [String] = []
        var localFilesSelectableIDs: [String] = []
        var savedPrefetchKey = ""
        var watchingPrefetchKey = ""
        var historyPrefetchKey = ""
        var playlistsPrefetchKey = ""
        var downloadsPrefetchKey = ""
        var watchStats: LibraryWatchStats = .empty
        var watchStatsDurationText = "—"
    }

    @MainActor
    private final class LibraryDerivedBootstrap {
        var snapshot: LibraryDerivedState?

        func getOrCompute(_ build: () -> LibraryDerivedState) -> LibraryDerivedState {
            if let snapshot { return snapshot }
            let computed = build()
            snapshot = computed
            return computed
        }

        func take() -> LibraryDerivedState? {
            defer { snapshot = nil }
            return snapshot
        }
    }

    private var activeDerived: LibraryDerivedState {
        if derived.isReady {
            return derived
        }
        return initialDerivedBootstrap.getOrCompute { buildFullDerivedState() }
    }

    private var viewingGateKey: ViewingGateKey {
        ViewingGateKey(
            cacheKey: viewingLimit.cacheKey,
            resolvedKey: resolvedViewingLimitKey,
            blockedIDs: blockedTitleIDs
        )
    }

    private var savedDerivedKey: SavedDerivedKey {
        SavedDerivedKey(
            libraryRevision: model.libraryRevision,
            gate: viewingGateKey,
            query: trimmedQuery,
            kind: kindFilter,
            sort: sortOrder
        )
    }

    private var watchingDerivedKey: ResumeDerivedKey {
        ResumeDerivedKey(
            revision: model.continueWatchingRevision,
            gate: viewingGateKey,
            query: trimmedQuery,
            kind: kindFilter,
            sort: sortOrder
        )
    }

    private var historyDerivedKey: ResumeDerivedKey {
        ResumeDerivedKey(
            revision: model.watchHistoryRevision,
            gate: viewingGateKey,
            query: trimmedQuery,
            kind: kindFilter,
            sort: sortOrder
        )
    }

    private var downloadsDerivedKey: DownloadsDerivedKey {
        DownloadsDerivedKey(
            downloadsRevision: model.downloadsRevision,
            downloadProgressRevision: model.downloadProgressRevision,
            watchedThreshold: model.settings.watchedThreshold,
            displayLanguage: model.settings.displayLanguage,
            gate: viewingGateKey,
            query: trimmedQuery,
            filter: downloadFilter,
            sort: sortOrder
        )
    }

    private var playlistsDerivedKey: PlaylistsDerivedKey {
        PlaylistsDerivedKey(
            playlistsRevision: model.playlistsRevision,
            hydratedMetaRevision: model.hydratedPlaylistMetaRevision,
            libraryRevision: model.libraryRevision,
            watchingRevision: model.continueWatchingRevision,
            historyRevision: model.watchHistoryRevision,
            gate: viewingGateKey,
            query: trimmedQuery,
            sort: sortOrder
        )
    }

    private var localFilesDerivedKey: LocalFilesDerivedKey {
        LocalFilesDerivedKey(
            files: model.localFiles.files,
            gate: viewingGateKey,
            query: trimmedQuery,
            sort: sortOrder
        )
    }

    private var watchStatsDerivedKey: WatchStatsDerivedKey {
        WatchStatsDerivedKey(
            historyRevision: model.watchHistoryRevision,
            watchingRevision: model.continueWatchingRevision,
            libraryRevision: model.libraryRevision,
            downloadProgressRevision: model.downloadProgressRevision,
            downloadsRevision: model.downloadsRevision,
            watchedThreshold: model.settings.watchedThreshold,
            displayLanguage: model.settings.displayLanguage,
            gate: viewingGateKey
        )
    }

    private var viewingAllowedLibrary: [SavedTitle] { activeDerived.viewingAllowedLibrary }
    private var viewingAllowedWatching: [Resume] { activeDerived.viewingAllowedWatching }
    private var viewingAllowedHistory: [Resume] { activeDerived.viewingAllowedHistory }
    private var viewingAllowedDownloads: [OfflineDownload] { activeDerived.viewingAllowedDownloads }
    private var viewingAllowedLocalFiles: [LocalMediaFile] { activeDerived.viewingAllowedLocalFiles }

    private var hiddenCountForCurrentSection: Int {
        guard viewingLimit.isRestricted else { return 0 }
        switch section {
        case .saved: return max(0, model.library.count - viewingAllowedLibrary.count)
        case .watching: return max(0, model.continueWatching.count - viewingAllowedWatching.count)
        case .history: return max(0, model.watchHistory.count - viewingAllowedHistory.count)
        case .downloads: return max(0, model.downloads.count - viewingAllowedDownloads.count)
        case .localFiles: return max(0, model.localFiles.files.count - viewingAllowedLocalFiles.count)
        case .playlists: return 0
        }
    }

    /// All non-completed downloads (downloading, paused, and failed) for active strip & badge.
    private var inProgressQueueDownloads: [OfflineDownload] {
        activeDerived.inProgressQueueDownloads
    }

    private var trimmedQuery: String {
        searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var hasActiveSearchOrFilter: Bool {
        if !trimmedQuery.isEmpty { return true }
        if showsKindFilter && kindFilter != .all { return true }
        if section == .downloads && downloadFilter != .all { return true }
        return false
    }

    private var availableSortOptions: [LibrarySort] {
        switch section {
        case .downloads, .localFiles:
            return [.recent, .titleAsc, .titleDesc, .sizeDesc]
        default:
            return [.recent, .titleAsc, .titleDesc]
        }
    }

    private var showsKindFilter: Bool {
        switch section {
        case .saved, .watching, .history: true
        default: false
        }
    }

    private var showsLayoutToggle: Bool {
        switch section {
        case .saved, .watching, .history, .playlists: true
        default: false
        }
    }

    private var supportsBatchSelection: Bool {
        !currentSectionSelectableIDs.isEmpty
    }

    private var watchStats: LibraryWatchStats {
        activeDerived.watchStats
    }

    private var watchedCompletedDownloads: [OfflineDownload] {
        activeDerived.watchedCompletedDownloads
    }

    private var watchedDownloadReclaimableBytes: Int64 {
        activeDerived.watchedDownloadReclaimableBytes
    }

    // MARK: - Body

    var body: some View {
        libraryBody
            .onChange(of: true, initial: true) { _, _ in
                if !derived.isReady {
                    derived = initialDerivedBootstrap.take() ?? buildFullDerivedState()
                }
            }
            .onChange(of: savedDerivedKey) { _, _ in
                recomputeSavedSlice()
            }
            .onChange(of: watchingDerivedKey) { _, _ in
                recomputeWatchingSlice()
            }
            .onChange(of: historyDerivedKey) { _, _ in
                recomputeHistorySlice()
            }
            .onChange(of: downloadsDerivedKey) { _, _ in
                recomputeDownloadsSlice()
            }
            .onChange(of: playlistsDerivedKey) { _, _ in
                recomputePlaylistsSlice()
            }
            .onChange(of: localFilesDerivedKey) { _, _ in
                recomputeLocalFilesSlice()
            }
            .onChange(of: watchStatsDerivedKey) { _, _ in
                recomputeWatchStatsSlice()
            }
            .onChange(of: model.pendingLibrarySection, initial: true) { _, next in
                guard let next, let wanted = LibrarySection.from(pendingValue: next) else { return }
                section = wanted
                model.pendingLibrarySection = nil
            }
            .onChange(of: section) { _, _ in
                if !searchQuery.isEmpty {
                    searchQuery = ""
                }
                isSelecting = false
                selectedIDs.removeAll()
                trashHiddenFlownIDs.removeAll()
                trashFadedOtherIDs.removeAll()
                trashRequest = nil
                focusedDownloadMetaID = nil
                if !availableSortOptions.contains(sortOrder) {
                    sortOrder = .recent
                }
            }
            .onChange(of: currentSectionSelectableIDs) { _, validIDs in
                if validIDs.isEmpty && isSelecting {
                    isSelecting = false
                    selectedIDs.removeAll()
                    return
                }
                guard !selectedIDs.isEmpty else { return }
                let validSet = Set(validIDs)
                let pruned = selectedIDs.intersection(validSet)
                if pruned != selectedIDs {
                    selectedIDs = pruned
                }
            }
            .task(id: viewingLimitTaskKey) {
                await resolveViewingLimits()
            }
            .task(id: "\(section.rawValue):\(model.playlists.count)") {
                if section == .playlists && !model.playlists.isEmpty {
                    await model.hydrateAllPlaylists()
                }
            }
            .task(id: "\(section.rawValue):\(model.downloads.count)") {
                if section == .downloads {
                    await refreshFreeDeviceBytes()
                }
            }
            .task(id: currentSectionPrefetchKey) {
                await prefetchVisibleArtwork()
            }
            .onAppear {
                networkMonitor.start()
            }
            .onDisappear {
                networkMonitor.stop()
            }
    }

    private var libraryBody: some View {
        libraryPresentations
    }

    private var libraryScrollContent: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: PolarSpacing.sm) {
                libraryBannersAndControls

                ZStack(alignment: .topLeading) {
                    sectionContent
                        .id(section)
                        .transition(.polarSwap(from: sectionEdge, reduced: reduceMotion))
                }
                .frame(maxWidth: .infinity, alignment: .topLeading)
                .animation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion), value: section)
            }
            .padding(.bottom, isSelecting ? 24 : PolarSpacing.lg)
        }
        .polarImmediateScrollTouches()
        .background(keyboardShortcutsLayer)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if isSelecting {
                batchSelectionBar
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.ui, reduced: reduceMotion), value: isSelecting)
    }

    @ViewBuilder
    private var libraryBannersAndControls: some View {
        if model.accountStatus.hasUnopenedSecrets {
            centeredListContainer {
                lockedSecretsBanner
            }
            .padding(.horizontal, horizontalGutter)
            .padding(.top, PolarSpacing.xxs)
        }

        if networkMonitor.isOffline {
            centeredListContainer {
                offlineGuidanceBanner
            }
            .padding(.horizontal, horizontalGutter)
        }

        sectionChipBar

        if !isSelecting && trimmedQuery.isEmpty {
            if watchStats.hasActivity {
                centeredListContainer {
                    watchStatsStrip
                }
                .padding(.horizontal, horizontalGutter)
            }

            if section != .downloads && !viewingAllowedDownloads.isEmpty {
                centeredListContainer {
                    downloadsSummaryCard
                }
                .padding(.horizontal, horizontalGutter)
            }
        }

        if showsKindFilter && kindFilter != .all {
            centeredListContainer {
                HStack(spacing: 8) {
                    PolarChip(selected: true) {
                        kindFilter = .all
                        feedbackCount += 1
                    } label: {
                        HStack(spacing: 6) {
                            Text(kindFilter.label)
                            Image(systemName: "xmark")
                                .font(.polar(11, weight: .bold, relativeTo: .caption2))
                        }
                    }
                    .accessibilityLabel(
                        PolarL10n.format("apple_library.clearFilterA11y", defaultValue: "Clear %1$@ filter", kindFilter.label)
                    )
                    Spacer(minLength: 0)
                }
            }
            .padding(.horizontal, horizontalGutter)
        }

        if let summary = filteredCountSummary {
            centeredListContainer {
                HStack(spacing: 8) {
                    Text(summary)
                        .font(.polar(.caption, weight: .medium).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                    Spacer()
                    if hasActiveSearchOrFilter {
                        Button {
                            clearCurrentFilters()
                        } label: {
                            Text(L10n.Common.clear)
                                .font(.polar(.caption, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .padding(.horizontal, 10)
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .padding(.horizontal, horizontalGutter)
        }

        if model.isSyncing && hasContentForCurrentSection {
            centeredListContainer {
                HStack(spacing: 8) {
                    ProgressView()
                        .controlSize(.small)
                        .tint(PolarColors.inkSecondary)
                    Text(PolarL10n.string("apple_library.syncingLibrary", defaultValue: "Syncing library…"))
                        .font(.polar(.caption, weight: .medium))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }
            .padding(.horizontal, horizontalGutter)
        }
    }

    private var libraryChrome: some View {
        libraryScrollContent
            .searchable(
                text: $searchQuery,
                placement: .navigationBarDrawer(displayMode: .automatic),
                prompt: PolarL10n.format(
                    "apple_library.searchSectionPrompt",
                    defaultValue: "Search %1$@",
                    section.title
                )
            )
            .scrollDismissesKeyboard(.interactively)
            .sensoryFeedback(.selection, trigger: section)
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle(
                isSelecting
                    ? PolarL10n.format("apple_library.selectedCount", defaultValue: "%1$lld Selected", Int64(selectedIDs.count))
                    : L10n.Library.title
            )
            .navigationBarTitleDisplayMode(isSelecting ? .inline : .large)
            .navigationDestination(isPresented: $showingCalendar) {
                CalendarView(model: model)
            }
            .toolbar {
                libraryToolbarContent
            }
            .refreshable {
                await refreshLibrary()
            }
    }

    @ToolbarContentBuilder
    private var libraryToolbarContent: some ToolbarContent {
        if isSelecting {
            ToolbarItem(placement: .topBarLeading) {
                Button(L10n.Common.cancel) {
                    exitSelectionMode()
                }
                .foregroundStyle(PolarColors.ink)
            }
            ToolbarItem(placement: .topBarTrailing) {
                let allIDs = currentSectionSelectableIDs
                let allSelected = !allIDs.isEmpty && selectedIDs.count == allIDs.count
                Button(
                    allSelected
                        ? PolarL10n.string("apple_library.deselectAll", defaultValue: "Deselect All")
                        : PolarL10n.string("apple_library.selectAll", defaultValue: "Select All")
                ) {
                    toggleSelectAll()
                }
                .foregroundStyle(PolarColors.ink)
                .disabled(allIDs.isEmpty)
            }
        } else {
            if #available(iOS 26.0, *) {
                ToolbarItem(placement: .topBarLeading) {
                    profileHeaderButton
                }
                .sharedBackgroundVisibility(.hidden)
            } else {
                ToolbarItem(placement: .topBarLeading) {
                    profileHeaderButton
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                libraryOptionsMenu
                    .foregroundStyle(PolarColors.ink)
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    model.showingSettings = true
                } label: {
                    Image(systemName: "gearshape")
                        .foregroundStyle(PolarColors.ink)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(L10n.Nav.settings)
            }
        }
    }

    private func refreshLibrary() async {
        await model.syncNow()
        model.reloadLocalState()
        if section == .playlists {
            await model.hydrateAllPlaylists()
        }
        if section == .downloads {
            await refreshFreeDeviceBytes()
        }
    }

    private var libraryAlerts: some View {
        libraryChrome
            .alert(L10n.Library.newPlaylist, isPresented: $showingNewPlaylist) {
                TextField(
                    PolarL10n.string("apple_library.playlistNamePlaceholder", defaultValue: "Playlist Name"),
                    text: $newPlaylistName
                )
                Button(PolarL10n.string("apple_library.create", defaultValue: "Create")) {
                    createPlaylistFromPrompt()
                }
                Button(L10n.Common.cancel, role: .cancel) {
                    newPlaylistName = ""
                    pendingBatchPlaylistCards = []
                }
            } message: {
                Text(
                    PolarL10n.string(
                        "apple_library.newPlaylistSyncMessage",
                        defaultValue: "Create a custom list synced across your signed-in devices."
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
                    text: $renamePlaylistText
                )
                Button(L10n.Common.save) {
                    saveRenamedPlaylist()
                }
                Button(L10n.Common.cancel, role: .cancel) { renamingPlaylist = nil }
            }
            .alert(
                PolarL10n.string("apple_library.renameLocalFile", defaultValue: "Rename Local File"),
                isPresented: Binding(
                    get: { localFileToRename != nil },
                    set: { if !$0 { localFileToRename = nil } }
                )
            ) {
                TextField(
                    PolarL10n.string("apple_library.displayNamePlaceholder", defaultValue: "Display Name"),
                    text: $renameLocalFileText
                )
                Button(L10n.Common.save) {
                    saveRenamedLocalFile()
                }
                Button(L10n.Common.cancel, role: .cancel) { localFileToRename = nil }
            }
    }

    private var libraryPlaylistAndDownloadDialogs: some View {
        libraryAlerts
            .confirmationDialog(
                PolarL10n.format(
                    "apple_library.deleteNamedConfirmTitle",
                    defaultValue: "Delete \"%1$@\"?",
                    playlistToDelete?.name ?? PolarL10n.string("apple_library.playlistSingular", defaultValue: "Playlist")
                ),
                isPresented: Binding(
                    get: { playlistToDelete != nil },
                    set: { if !$0 { playlistToDelete = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_library.deletePlaylist", defaultValue: "Delete Playlist"), role: .destructive) {
                    confirmDeletePlaylist()
                }
                Button(L10n.Common.cancel, role: .cancel) { playlistToDelete = nil }
            } message: {
                Text(
                    PolarL10n.string(
                        "apple_library.deletePlaylistNote",
                        defaultValue: "Deleting a playlist doesn't remove its titles from My List or Watched."
                    )
                )
            }
            .confirmationDialog(
                PolarL10n.string("apple_library.deleteDownloadConfirmTitle", defaultValue: "Delete Download?"),
                isPresented: Binding(
                    get: { downloadToDelete != nil },
                    set: { if !$0 { downloadToDelete = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_library.deleteDownload", defaultValue: "Delete Download"), role: .destructive) {
                    confirmDeleteSingleDownload()
                }
                Button(L10n.Common.cancel, role: .cancel) { downloadToDelete = nil }
            } message: {
                if let dl = downloadToDelete {
                    Text(
                        PolarL10n.format(
                            "apple_library.deleteDownloadConfirmMessage",
                            defaultValue: "Remove \"%1$@\" from offline storage on this device?",
                            dl.name
                        )
                    )
                }
            }
            .confirmationDialog(
                PolarL10n.format(
                    "apple_library.deleteAllDownloadsForShowTitle",
                    defaultValue: "Delete All Downloads for \"%1$@\"?",
                    downloadGroupToDelete?.name ?? PolarL10n.string("apple_library.showFallback", defaultValue: "Show")
                ),
                isPresented: Binding(
                    get: { downloadGroupToDelete != nil },
                    set: { if !$0 { downloadGroupToDelete = nil } }
                ),
                titleVisibility: .visible
            ) {
                if let group = downloadGroupToDelete {
                    let freed = LibraryDateFormatting.byteCount(group.totalBytes)
                    Button(
                        PolarL10n.format(
                            "apple_library.deleteEpisodesWithSize",
                            defaultValue: "Delete %1$lld Episodes (%2$@)",
                            Int64(group.items.count),
                            freed
                        ),
                        role: .destructive
                    ) {
                        confirmDeleteDownloadGroup(group, freedLabel: freed)
                    }
                }
                Button(L10n.Common.cancel, role: .cancel) { downloadGroupToDelete = nil }
            } message: {
                Text(
                    PolarL10n.string(
                        "apple_library.deleteAllEpisodesConfirmMessage",
                        defaultValue: "All downloaded episodes for this show will be removed from this device."
                    )
                )
            }
            .confirmationDialog(
                PolarL10n.string("apple_library.deleteAllWatchedDownloadsTitle", defaultValue: "Delete All Watched Downloads?"),
                isPresented: $confirmingDeleteWatchedDownloads,
                titleVisibility: .visible
            ) {
                Button(deleteWatchedDownloadsButtonTitle, role: .destructive) {
                    confirmDeleteWatchedDownloads()
                }
                Button(L10n.Common.cancel, role: .cancel) {}
            } message: {
                Text(deleteWatchedDownloadsDialogMessage)
            }
    }

    private var libraryLocalAndBatchDialogs: some View {
        libraryPlaylistAndDownloadDialogs
            .confirmationDialog(
                PolarL10n.string("apple_library.removeLocalFileConfirmTitle", defaultValue: "Remove Local File?"),
                isPresented: Binding(
                    get: { localFileToRemove != nil },
                    set: { if !$0 { localFileToRemove = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_library.removeFromList", defaultValue: "Remove from List"), role: .destructive) {
                    confirmRemoveLocalFile()
                }
                Button(L10n.Common.cancel, role: .cancel) { localFileToRemove = nil }
            } message: {
                if let file = localFileToRemove {
                    Text(
                        PolarL10n.format(
                            "apple_library.removeLocalFileConfirmMessage",
                            defaultValue: "Removes \"%1$@\" from Polarity's list. The original file in Files stays untouched.",
                            file.name
                        )
                    )
                }
            }
            .confirmationDialog(
                PolarL10n.string("apple_library.clearAllLocalFilesConfirmTitle", defaultValue: "Clear All Local Files?"),
                isPresented: $confirmingClearLocalFiles,
                titleVisibility: .visible
            ) {
                Button(
                    PolarL10n.format(
                        "apple_library.clearFilesCount",
                        defaultValue: "Clear %1$lld Files",
                        Int64(viewingAllowedLocalFiles.count)
                    ),
                    role: .destructive
                ) {
                    confirmClearLocalFiles()
                }
                Button(L10n.Common.cancel, role: .cancel) {}
            } message: {
                Text(
                    PolarL10n.string(
                        "apple_library.clearAllLocalFilesConfirmMessage",
                        defaultValue: "Removes all imported entries from Polarity's list. Your original files in the Files app stay untouched."
                    )
                )
            }
    }

    private var libraryPresentations: some View {
        libraryLocalAndBatchDialogs
            .coordinateSpace(name: PolarTrashCoordinateSpace.name)
            .onPreferenceChange(PolarTrashFramesPreferenceKey.self) { frames in
                trashFrameStore.update(frames)
            }
            .polarTrashPresenter(request: $trashRequest)
            .sheet(item: $playlistPickerTarget) { target in
                PlaylistPickerSheet(card: target.card, model: model)
                    .polarPreferences(model.appearancePreferences)
                    .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                    .environment(\.polarToast, polarToast)
                    .tint(PolarColors.ink)
            }
            .sheet(isPresented: $showingWatchStats) {
                WatchStatsSheetView(
                    stats: watchStats,
                    profileName: model.activeProfile?.name,
                    onOpenSection: { target in
                        showingWatchStats = false
                        switchToSection(target)
                    }
                )
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
                .presentationBackground(PolarColors.sheet)
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .environment(\.polarToast, polarToast)
                .tint(PolarColors.ink)
            }
            .fileImporter(
                isPresented: $showingFileImporter,
                allowedContentTypes: LocalFilesManager.supportedVideoTypes,
                allowsMultipleSelection: true
            ) { result in
                handleFileImportResult(result)
            }
            .fullScreenCover(item: $activePlayback, onDismiss: {
                activeSecurityStop?()
                activeSecurityStop = nil
            }) { playback in
                PlayerView(request: playback, model: model)
                    .polarPreferences(model.appearancePreferences)
                    .environment(\.polarToast, polarToast)
            }
    }

    private var deleteWatchedDownloadsButtonTitle: String {
        let count = watchedCompletedDownloads.count
        if watchedDownloadReclaimableBytes > 0 {
            let size = LibraryDateFormatting.byteCount(watchedDownloadReclaimableBytes)
            return PolarL10n.format(
                "apple_library.deleteWatchedWithSize",
                defaultValue: "Delete %1$lld Watched · Free %2$@",
                Int64(count),
                size
            )
        }
        return PolarL10n.format(
            "apple_library.deleteWatchedCount",
            defaultValue: "Delete %1$lld Watched",
            Int64(count)
        )
    }

    private var deleteWatchedDownloadsDialogMessage: String {
        if watchedDownloadReclaimableBytes > 0 {
            let size = LibraryDateFormatting.byteCount(watchedDownloadReclaimableBytes)
            return PolarL10n.format(
                "apple_library.deleteWatchedDownloadsWithSizeMessage",
                defaultValue: "Removes %1$lld watched offline downloads from this device to free %2$@.",
                Int64(watchedCompletedDownloads.count),
                size
            )
        }
        return PolarL10n.string(
            "apple_library.deleteWatchedDownloadsMessage",
            defaultValue: "This removes watched offline downloads from this device to free up storage."
        )
    }

    private func saveRenamedPlaylist() {
        if let target = renamingPlaylist {
            let trimmed = String(renamePlaylistText.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
            if !trimmed.isEmpty {
                do {
                    try model.renamePlaylist(id: target.id, name: trimmed)
                    playlistError = nil
                    feedbackCount += 1
                } catch {
                    playlistError = CoreDiagnostics.redact(error.localizedDescription)
                }
            }
        }
        renamingPlaylist = nil
    }

    private func saveRenamedLocalFile() {
        if let file = localFileToRename {
            let trimmed = renameLocalFileText.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
                model.localFiles.rename(id: file.id, to: trimmed)
                feedbackCount += 1
            }
        }
        localFileToRename = nil
    }

    private func confirmDeletePlaylist() {
        if let target = playlistToDelete {
            do {
                try model.deletePlaylist(id: target.id)
                playlistError = nil
                feedbackCount += 1
                polarToast?.show(
                    PolarL10n.format("apple_library.toastDeletedNamed", defaultValue: "Deleted \"%1$@\"", target.name),
                    tone: .info
                )
            } catch {
                playlistError = CoreDiagnostics.redact(error.localizedDescription)
            }
        }
        playlistToDelete = nil
    }

    private func confirmDeleteSingleDownload() {
        if let dl = downloadToDelete {
            model.deleteDownload(id: dl.id)
            feedbackCount += 1
            polarToast?.show(
                PolarL10n.string("apple_library.toastRemovedDownload", defaultValue: "Removed download"),
                tone: .info
            )
        }
        downloadToDelete = nil
    }

    private func confirmDeleteDownloadGroup(_ group: DownloadTitleGroup, freedLabel: String) {
        for dl in group.items {
            model.deleteDownload(id: dl.id)
        }
        feedbackCount += 1
        polarToast?.show(
            PolarL10n.format("apple_library.toastFreedSize", defaultValue: "Freed %1$@", freedLabel),
            tone: .info
        )
        downloadGroupToDelete = nil
    }

    private func confirmDeleteWatchedDownloads() {
        let ids = watchedCompletedDownloads.map(\.id)
        let bytes = watchedDownloadReclaimableBytes
        for id in ids {
            model.deleteDownload(id: id)
        }
        feedbackCount += 1
        if bytes > 0 {
            polarToast?.show(
                PolarL10n.format(
                    "apple_library.toastFreedSize",
                    defaultValue: "Freed %1$@",
                    LibraryDateFormatting.byteCount(bytes)
                ),
                tone: .success
            )
        }
    }

    private func confirmRemoveLocalFile() {
        if let file = localFileToRemove {
            model.localFiles.remove(id: file.id)
            LocalVideoPreviewCache.shared.remove(for: file.id)
            feedbackCount += 1
        }
        localFileToRemove = nil
    }

    private func confirmClearLocalFiles() {
        model.localFiles.clearAll()
        LocalVideoPreviewCache.shared.clearAll()
        feedbackCount += 1
        polarToast?.show(
            PolarL10n.string("apple_library.toastClearedLocalFiles", defaultValue: "Cleared local file list"),
            tone: .info
        )
    }

    private func handleFileImportResult(_ result: Result<[URL], Error>) {
        switch result {
        case let .success(urls):
            let imported = model.localFiles.importURLs(urls)
            if let err = model.localFiles.lastImportError {
                localFileError = CoreDiagnostics.redact(err)
            } else {
                localFileError = nil
            }
            if !imported.isEmpty {
                feedbackCount += 1
                polarToast?.show(
                    imported.count == 1
                        ? PolarL10n.format("apple_library.toastAddedNamed", defaultValue: "Added \"%1$@\"", imported[0].name)
                        : PolarL10n.format(
                            "apple_library.toastAddedLocalFiles",
                            defaultValue: "Added %1$lld local files",
                            Int64(imported.count)
                        ),
                    tone: .success
                )
            }
        case let .failure(error):
            localFileError = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    // MARK: - Keyboard Shortcuts (iPadOS / Hardware Keyboards)

    private var keyboardShortcutsLayer: some View {
        ZStack {
            Button("") {
                if model.playlists.count < 100 {
                    pendingBatchPlaylistCards = []
                    showingNewPlaylist = true
                }
            }
            .keyboardShortcut("n", modifiers: .command)

            Button("") {
                showingFileImporter = true
            }
            .keyboardShortcut("o", modifiers: .command)

            if supportsBatchSelection {
                Button("") {
                    if !isSelecting {
                        isSelecting = true
                        selectedIDs = Set(currentSectionSelectableIDs)
                        feedbackCount += 1
                    } else {
                        toggleSelectAll()
                    }
                }
                .keyboardShortcut("a", modifiers: .command)
            }

            if isSelecting {
                Button("") {
                    exitSelectionMode()
                }
                .keyboardShortcut(.escape, modifiers: [])
            }
        }
        .frame(width: 0, height: 0)
        .opacity(0.001)
        .accessibilityHidden(true)
    }

    // MARK: - Header, Notices, Watch Stats & Downloads Summary

    @ViewBuilder
    private func centeredListContainer<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        HStack(spacing: 0) {
            Spacer(minLength: 0)
            content()
                .frame(maxWidth: maxListWidth, alignment: .leading)
            Spacer(minLength: 0)
        }
    }

    private var profileHeaderButton: some View {
        let active = model.activeProfile
        let displayName = active?.name.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return Button {
            PolarHaptics.selection()
            model.showingProfileSwitcher = true
        } label: {
            HStack(spacing: 8) {
                ProfileAvatarView(
                    avatarID: active?.avatar,
                    name: displayName.isEmpty ? L10n.Account.guestMode : displayName,
                    size: 28,
                    showBorder: false,
                    cornerRadius: 6
                )
                .polarProfileAvatarAnchor(for: .library)
                if !displayName.isEmpty {
                    Text(displayName)
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .layoutPriority(1)
                } else if model.accountStatus.signedIn {
                    Text(L10n.Nav.profiles)
                        .font(.polar(.subheadline, weight: .medium))
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(1)
                        .layoutPriority(1)
                }
            }
            .padding(.trailing, 4)
            .frame(minWidth: 44, maxWidth: 180, minHeight: 44, alignment: .leading)
            .fixedSize(horizontal: true, vertical: false)
            .contentShape(Rectangle())
        }
        .buttonStyle(PolarIconPressStyle())
        .fixedSize(horizontal: true, vertical: false)
        .accessibilityLabel(model.accountStatus.signedIn ? L10n.Profile.switchProfile : L10n.Account.signIn)
    }

    private var lockedSecretsBanner: some View {
        Button {
            model.showingSettings = true
        } label: {
            PolarNoticeCard(
                icon: "lock.trianglebadge.exclamationmark.fill",
                title: PolarL10n.string("apple_library.syncPassphraseNeededTitle", defaultValue: "Sync Passphrase Needed"),
                message: PolarL10n.string(
                    "apple_library.syncPassphraseNeededMessage",
                    defaultValue: "Enter your passphrase in Settings → Account to unlock your synced add-ons and keys."
                ),
                tint: PolarColors.warning
            ) {
                Image(systemName: "chevron.forward")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .padding(.top, 2)
            }
        }
        .buttonStyle(.plain)
        .accessibilityHint(
            PolarL10n.string(
                "apple_library.syncPassphraseNeededHint",
                defaultValue: "Opens Settings to unlock your sync passphrase"
            )
        )
    }

    private var offlineGuidanceBanner: some View {
        PolarNoticeCard(
            icon: "wifi.slash",
            title: PolarL10n.string("apple_library.youreOffline", defaultValue: "You're Offline"),
            message: PolarL10n.string(
                "apple_library.offlineGuidanceMessage",
                defaultValue: "Your Downloads and Local Files are ready to play in Airplane Mode."
            ),
            tint: PolarColors.inkSecondary
        ) {
            if section != .downloads {
                Button(L10n.Library.downloads) {
                    switchToSection(.downloads)
                }
                .font(.polar(.caption, weight: .semibold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)
                .frame(minHeight: 44)
                .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .fixedSize()
            } else {
                Button(PolarL10n.string("apple_library.localFiles", defaultValue: "Local Files")) {
                    switchToSection(.localFiles)
                }
                .font(.polar(.caption, weight: .semibold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)
                .frame(minHeight: 44)
                .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .fixedSize()
            }
        }
    }

    /// Compact editorial Watch Stats strip (Watched titles, Episodes watched, Watch time) opening full insights sheet.
    private var watchStatsStrip: some View {
        let stats = watchStats
        let durationText = activeDerived.watchStatsDurationText
        return Button {
            PolarHaptics.selection()
            showingWatchStats = true
        } label: {
            HStack(spacing: 12) {
                HStack(spacing: 0) {
                    statMetricCell(
                        value: PolarL10n.shared.formatNumber(stats.watchedTitlesCount),
                        label: PolarL10n.string("apple_library.watched", defaultValue: "Watched")
                    )
                    statDivider
                    statMetricCell(
                        value: PolarL10n.shared.formatNumber(stats.episodesWatchedCount),
                        label: stats.episodesWatchedCount == 1
                            ? PolarL10n.string("apple_library.episodeSingular", defaultValue: "Episode")
                            : L10n.Detail.episodes
                    )
                    statDivider
                    statMetricCell(
                        value: durationText,
                        label: PolarL10n.string("apple_library.watchTime", defaultValue: "Watch Time")
                    )
                }
                .frame(maxWidth: .infinity)

                Image(systemName: "chevron.forward")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .frame(minHeight: 58)
            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
            )
            .contentShape(RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            PolarL10n.format(
                "apple_library.watchStatsStripA11y",
                defaultValue: "Watch stats: %1$lld watched, %2$@, %3$@ total watch time",
                Int64(stats.watchedTitlesCount),
                L10n.Media.episodes(count: stats.episodesWatchedCount),
                durationText
            )
        )
        .accessibilityHint(PolarL10n.string("apple_library.watchStatsStripHint", defaultValue: "Opens Watch Insights"))
    }

    private func statMetricCell(value: String, label: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(value)
                .font(.polar(16, weight: .bold, relativeTo: .headline).monospacedDigit())
                .foregroundStyle(PolarColors.ink)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
            Text(label)
                .polarText(.caption)
                .foregroundStyle(PolarColors.inkSecondary)
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var statDivider: some View {
        Rectangle()
            .fill(PolarColors.hairline)
            .frame(width: 1, height: 26)
            .padding(.horizontal, 10)
            .accessibilityHidden(true)
    }

    /// Prominent Downloads summary card reflecting downloading, paused, failed, and ready-offline items.
    private var downloadsSummaryCard: some View {
        let queue = inProgressQueueDownloads
        let downloading = queue.filter { $0.state == .downloading }
        let paused = queue.filter { $0.state == .paused }
        let failed = queue.filter { $0.state == .failed }
        let completed = viewingAllowedDownloads.filter { $0.state == .done }

        let activeTransfer = downloading + paused
        let received = activeTransfer.reduce(UInt64(0)) { $0 + $1.received }
        let total = activeTransfer.reduce(UInt64(0)) { $0 + ($1.total ?? 0) }
        let fraction = total > 0 ? min(1.0, Double(received) / Double(total)) : 0
        let completedBytes = completed.reduce(Int64(0)) { $0 + Int64($1.total ?? $1.received) }
        let featured = downloading.first ?? paused.first ?? failed.first ?? completed.first

        let headline: String = {
            if !downloading.isEmpty {
                return downloading.count == 1
                    ? PolarL10n.format("apple_library.downloadingNamed", defaultValue: "Downloading %1$@", downloading[0].name)
                    : PolarL10n.format(
                        "apple_library.downloadingTitlesCount",
                        defaultValue: "Downloading %1$lld titles",
                        Int64(downloading.count)
                    )
            }
            if !failed.isEmpty && paused.isEmpty {
                return failed.count == 1
                    ? PolarL10n.string("apple_library.downloadFailed", defaultValue: "Download Failed")
                    : PolarL10n.format(
                        "apple_library.downloadsFailedCount",
                        defaultValue: "%1$lld Downloads Failed",
                        Int64(failed.count)
                    )
            }
            if !paused.isEmpty {
                return paused.count == 1
                    ? PolarL10n.string("apple_library.downloadPaused", defaultValue: "Download Paused")
                    : PolarL10n.format(
                        "apple_library.downloadsPausedCount",
                        defaultValue: "%1$lld Downloads Paused",
                        Int64(paused.count)
                    )
            }
            return L10n.Library.downloads
        }()

        let subtitle: String = {
            if !queue.isEmpty {
                var parts: [String] = []
                if !downloading.isEmpty {
                    parts.append(
                        total > 0
                            ? LibraryDateFormatting.percent(fraction)
                            : PolarL10n.string("apple_library.downloadStarting", defaultValue: "Starting…")
                    )
                }
                if !paused.isEmpty {
                    parts.append(
                        PolarL10n.format("apple_library.countPaused", defaultValue: "%1$lld paused", Int64(paused.count))
                    )
                }
                if !failed.isEmpty {
                    parts.append(
                        PolarL10n.format("apple_library.countFailed", defaultValue: "%1$lld failed", Int64(failed.count))
                    )
                }
                if !completed.isEmpty {
                    parts.append(
                        PolarL10n.format(
                            "apple_library.countReadyOffline",
                            defaultValue: "%1$lld ready offline",
                            Int64(completed.count)
                        )
                    )
                }
                return parts.joined(separator: " · ")
            }
            let sizeStr = LibraryDateFormatting.byteCount(completedBytes)
            return PolarL10n.format(
                "apple_library.titlesReadyOfflineWithSize",
                defaultValue: "%1$lld titles ready offline · %2$@",
                Int64(completed.count),
                sizeStr
            )
        }()

        let statusTint: Color = {
            if !failed.isEmpty && downloading.isEmpty { return PolarColors.danger }
            if !paused.isEmpty && downloading.isEmpty { return PolarColors.warning }
            return PolarColors.inkSecondary
        }()

        return Button {
            switchToSection(.downloads)
        } label: {
            HStack(spacing: 12) {
                if let art = featured?.poster ?? featured?.background {
                    PolarImage(url: art, maxPixelSize: 160)
                        .frame(width: 40, height: 54)
                        .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                        )
                } else {
                    PolarMonochromeIconTile(
                        !failed.isEmpty && downloading.isEmpty ? "exclamationmark.triangle.fill" : "arrow.down.circle.fill",
                        size: 40,
                        cornerRadius: PolarRadii.episodeStill,
                        tint: !failed.isEmpty && downloading.isEmpty ? PolarColors.danger : PolarColors.ink
                    )
                }

                VStack(alignment: .leading, spacing: 4) {
                    Text(headline)
                        .polarText(.headline)
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(1)

                    Text(subtitle)
                        .font(.polar(.caption, weight: .medium).monospacedDigit())
                        .foregroundStyle(statusTint)
                        .lineLimit(1)

                    if !activeTransfer.isEmpty {
                        ProgressView(value: fraction)
                            .tint(downloading.isEmpty ? PolarColors.warning : accent)
                    }
                }

                Spacer(minLength: 6)

                Image(systemName: "chevron.forward")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
                    .accessibilityHidden(true)
            }
            .padding(12)
            .frame(minHeight: 58)
            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
            )
            .contentShape(RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(headline), \(subtitle)")
        .accessibilityHint(PolarL10n.string("apple_library.opensDownloadsHint", defaultValue: "Opens Downloads"))
    }

    /// Single consolidated native iOS menu holding Filter, Sort, Grid/List, Select, and section actions.
    private var libraryOptionsMenu: some View {
        Menu {
            if showsKindFilter {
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
            } else if section == .downloads && !viewingAllowedDownloads.isEmpty {
                Menu {
                    ForEach(DownloadFilter.allCases) { filter in
                        Button {
                            downloadFilter = filter
                            feedbackCount += 1
                        } label: {
                            if downloadFilter == filter {
                                Label(filter.label, systemImage: "checkmark")
                            } else {
                                Text(filter.label)
                            }
                        }
                    }
                } label: {
                    Label(
                        PolarL10n.format("apple_library.filterCurrent", defaultValue: "Filter: %1$@", downloadFilter.label),
                        systemImage: "line.3.horizontal.decrease.circle"
                    )
                }
            }

            if hasContentForCurrentSection {
                Menu {
                    ForEach(availableSortOptions) { option in
                        Button {
                            sortOrder = option
                            feedbackCount += 1
                        } label: {
                            if sortOrder == option {
                                Label(option.label, systemImage: "checkmark")
                            } else {
                                Text(option.label)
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

            if showsLayoutToggle && hasContentForCurrentSection {
                Button {
                    let next: DisplayMode = displayMode == .grid ? .list : .grid
                    if reduceMotion {
                        displayMode = next
                    } else {
                        withAnimation(PolarMotion.quick) { displayMode = next }
                    }
                    feedbackCount += 1
                } label: {
                    Label(
                        displayMode == .grid
                            ? PolarL10n.string("apple_library.viewAsList", defaultValue: "View as List")
                            : PolarL10n.string("apple_library.viewAsGrid", defaultValue: "View as Grid"),
                        systemImage: displayMode == .grid ? "list.bullet" : "square.grid.2x2"
                    )
                }
            }

            if supportsBatchSelection {
                Button {
                    isSelecting = true
                    selectedIDs.removeAll()
                    feedbackCount += 1
                } label: {
                    Label(
                        PolarL10n.string("apple_library.selectItems", defaultValue: "Select Items"),
                        systemImage: "checkmark.circle"
                    )
                }
            }

            if section == .playlists {
                Divider()
                Button {
                    pendingBatchPlaylistCards = []
                    showingNewPlaylist = true
                } label: {
                    Label(L10n.Library.newPlaylist, systemImage: "plus")
                }
                .disabled(model.playlists.count >= 100)
            } else if section == .localFiles {
                Divider()
                Button {
                    showingFileImporter = true
                } label: {
                    Label(
                        PolarL10n.string("apple_library.importVideoFiles", defaultValue: "Import Video Files"),
                        systemImage: "folder.badge.plus"
                    )
                }
                if !viewingAllowedLocalFiles.isEmpty {
                    Button(role: .destructive) {
                        confirmingClearLocalFiles = true
                    } label: {
                        Label(
                            PolarL10n.string("apple_library.clearAllLocalFiles", defaultValue: "Clear All Local Files"),
                            systemImage: "trash"
                        )
                    }
                }
            } else if section == .downloads && !watchedCompletedDownloads.isEmpty {
                Divider()
                let watchedLabel: String = if watchedDownloadReclaimableBytes > 0 {
                    PolarL10n.format(
                        "apple_library.deleteAllWatchedWithSize",
                        defaultValue: "Delete All Watched (%1$lld · %2$@)",
                        Int64(watchedCompletedDownloads.count),
                        LibraryDateFormatting.byteCount(watchedDownloadReclaimableBytes)
                    )
                } else {
                    PolarL10n.format(
                        "apple_library.deleteAllWatchedCount",
                        defaultValue: "Delete All Watched (%1$lld)",
                        Int64(watchedCompletedDownloads.count)
                    )
                }
                Button(role: .destructive) {
                    confirmingDeleteWatchedDownloads = true
                } label: {
                    Label(watchedLabel, systemImage: "trash")
                }
            }

            if watchStats.hasActivity {
                Divider()
                Button {
                    showingWatchStats = true
                } label: {
                    Label(
                        PolarL10n.string("apple_library.watchInsights", defaultValue: "Watch Insights"),
                        systemImage: "chart.bar"
                    )
                }
            }

            if model.settings.showCalendar {
                Divider()
                Button {
                    showingCalendar = true
                } label: {
                    Label(
                        PolarL10n.string("apple_library.releaseCalendar", defaultValue: "Release Calendar"),
                        systemImage: "calendar"
                    )
                }
            }
        } label: {
            Image(systemName: "ellipsis.circle")
                .foregroundStyle(PolarColors.ink)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(PolarL10n.string("apple_library.libraryOptionsA11y", defaultValue: "Library Options"))
    }

    /// Horizontal section switcher with high-contrast Light/Dark selection styling (r10, minHeight 44) + subtle scroll-edge fade cue.
    private var sectionChipBar: some View {
        let queueCount = inProgressQueueDownloads.count
        return ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(LibrarySection.allCases) { sec in
                        let isSelected = section == sec
                        Button {
                            switchToSection(sec)
                        } label: {
                            HStack(spacing: 6) {
                                Text(sec.title)
                                    .lineLimit(1)
                                if sec == .downloads && queueCount > 0 {
                                    Text(PolarL10n.shared.formatNumber(queueCount))
                                        .font(.polar(.caption2, weight: .bold).monospacedDigit())
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 2)
                                        .background(
                                            isSelected ? accent.opacity(0.90) : PolarColors.fill4,
                                            in: Capsule()
                                        )
                                        .foregroundStyle(
                                            isSelected
                                                ? PolarColors.accentForeground(forHex: accentHex)
                                                : PolarColors.ink
                                        )
                                }
                            }
                            .contentShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                        }
                        .buttonStyle(LibrarySectionPillStyle(selected: isSelected))
                        .accessibilityAddTraits(isSelected ? .isSelected : [])
                        .id(sec)
                    }
                }
                .padding(.horizontal, horizontalGutter)
                .padding(.vertical, PolarSpacing.xxs)
            }
            .polarImmediateScrollTouches()
            .clipped()
            .overlay(alignment: .trailing) {
                if section != .localFiles {
                    LinearGradient(
                        colors: [PolarColors.canvas.opacity(0), PolarColors.canvas],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                    .frame(width: 24)
                    .allowsHitTesting(false)
                }
            }
            .onChange(of: section, initial: true) { _, next in
                if reduceMotion {
                    proxy.scrollTo(next, anchor: .center)
                } else {
                    withAnimation(PolarMotion.snappy) {
                        proxy.scrollTo(next, anchor: .center)
                    }
                }
            }
        }
    }

    private func switchToSection(_ target: LibrarySection) {
        guard target != section else { return }
        sectionEdge = PolarMotion.edge(from: section, to: target, in: LibrarySection.allCases)
        withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) {
            section = target
        }
    }

    private var hasContentForCurrentSection: Bool {
        switch section {
        case .saved: !viewingAllowedLibrary.isEmpty
        case .watching: !viewingAllowedWatching.isEmpty
        case .history: !viewingAllowedHistory.isEmpty
        case .playlists: !model.playlists.isEmpty
        case .downloads: !viewingAllowedDownloads.isEmpty
        case .localFiles: !viewingAllowedLocalFiles.isEmpty
        }
    }

    private var filteredCountSummary: String? {
        guard hasActiveSearchOrFilter else { return nil }
        switch section {
        case .saved:
            let total = viewingAllowedLibrary.count
            guard total > 0 else { return nil }
            return PolarL10n.format(
                "apple_library.filteredCountTitles",
                defaultValue: "%1$lld of %2$lld titles",
                Int64(filteredSaved.count),
                Int64(total)
            )
        case .watching:
            let total = viewingAllowedWatching.count
            guard total > 0 else { return nil }
            return PolarL10n.format(
                "apple_library.filteredCountTitles",
                defaultValue: "%1$lld of %2$lld titles",
                Int64(filteredWatching.count),
                Int64(total)
            )
        case .history:
            let total = viewingAllowedHistory.count
            guard total > 0 else { return nil }
            return PolarL10n.format(
                "apple_library.filteredCountTitles",
                defaultValue: "%1$lld of %2$lld titles",
                Int64(filteredHistory.count),
                Int64(total)
            )
        case .playlists:
            let total = model.playlists.count
            guard total > 0 else { return nil }
            return PolarL10n.format(
                "apple_library.filteredCountPlaylists",
                defaultValue: "%1$lld of %2$lld playlists",
                Int64(filteredPlaylists.count),
                Int64(total)
            )
        case .downloads:
            let total = viewingAllowedDownloads.count
            guard total > 0 else { return nil }
            return PolarL10n.format(
                "apple_library.filteredCountDownloads",
                defaultValue: "%1$lld of %2$lld downloads",
                Int64(filteredDownloads.count),
                Int64(total)
            )
        case .localFiles:
            let total = viewingAllowedLocalFiles.count
            guard total > 0 else { return nil }
            return PolarL10n.format(
                "apple_library.filteredCountFiles",
                defaultValue: "%1$lld of %2$lld files",
                Int64(filteredLocalFiles.count),
                Int64(total)
            )
        }
    }

    // MARK: - Filtered / Sorted Data (Cached Outside Body)

    private var filteredSaved: [SavedTitle] { activeDerived.filteredSaved }
    private var filteredWatching: [Resume] { activeDerived.filteredWatching }
    private var filteredHistory: [Resume] { activeDerived.filteredHistory }
    private var filteredPlaylists: [PlaylistRecord] { activeDerived.filteredPlaylists }
    private var filteredDownloads: [OfflineDownload] { activeDerived.filteredDownloads }
    private var filteredLocalFiles: [LocalMediaFile] { activeDerived.filteredLocalFiles }

    private var currentSectionSelectableIDs: [String] {
        switch section {
        case .saved: activeDerived.savedSelectableIDs
        case .watching: activeDerived.watchingSelectableIDs
        case .history: activeDerived.historySelectableIDs
        case .playlists: activeDerived.playlistsSelectableIDs
        case .downloads: activeDerived.downloadsSelectableIDs
        case .localFiles: activeDerived.localFilesSelectableIDs
        }
    }

    private var currentSectionPrefetchKey: String {
        switch section {
        case .saved: "saved:\(activeDerived.savedPrefetchKey)"
        case .watching: "watching:\(activeDerived.watchingPrefetchKey)"
        case .history: "history:\(activeDerived.historyPrefetchKey)"
        case .playlists: "playlists:\(activeDerived.playlistsPrefetchKey):\(model.hydratedPlaylistMeta.count)"
        case .downloads: "downloads:\(activeDerived.downloadsPrefetchKey)"
        case .localFiles: "local"
        }
    }

    private func prefetchVisibleArtwork() async {
        let urls: [String]
        let maxPixelSize: Int
        switch section {
        case .saved:
            urls = filteredSaved.prefix(18).compactMap(\.poster).filter { !$0.isEmpty }
            maxPixelSize = 480
        case .watching:
            urls = filteredWatching.prefix(12).compactMap { $0.background ?? $0.poster }.filter { !$0.isEmpty }
            maxPixelSize = 640
        case .history:
            urls = filteredHistory.prefix(12).compactMap { $0.background ?? $0.poster }.filter { !$0.isEmpty }
            maxPixelSize = 640
        case .playlists:
            var list: [String] = []
            list.reserveCapacity(24)
            for playlist in filteredPlaylists.prefix(12) {
                for entry in hydratedEntries(for: playlist).prefix(4) {
                    if let poster = entry.poster, !poster.isEmpty {
                        list.append(poster)
                    }
                }
            }
            urls = list
            maxPixelSize = 320
        case .downloads:
            urls = filteredDownloads.prefix(12).compactMap { $0.background ?? $0.poster }.filter { !$0.isEmpty }
            maxPixelSize = 320
        case .localFiles:
            return
        }
        guard !urls.isEmpty else { return }
        await ImagePipeline.shared.prefetch(urls: urls, maxPixelSize: maxPixelSize)
    }

    private func buildFullDerivedState() -> LibraryDerivedState {
        var state = LibraryDerivedState()
        state.isReady = true
        populateSavedSlice(into: &state)
        populateWatchingSlice(into: &state)
        populateHistorySlice(into: &state)
        populateDownloadsSlice(into: &state)
        populatePlaylistsSlice(into: &state)
        populateLocalFilesSlice(into: &state)
        populateWatchStatsSlice(into: &state)
        return state
    }

    private func adoptBootstrapIfNeeded() {
        if !derived.isReady {
            derived = initialDerivedBootstrap.take() ?? buildFullDerivedState()
        }
    }

    private func recomputeSavedSlice() {
        adoptBootstrapIfNeeded()
        populateSavedSlice(into: &derived)
    }

    private func recomputeWatchingSlice() {
        adoptBootstrapIfNeeded()
        populateWatchingSlice(into: &derived)
    }

    private func recomputeHistorySlice() {
        adoptBootstrapIfNeeded()
        populateHistorySlice(into: &derived)
    }

    private func recomputeDownloadsSlice() {
        adoptBootstrapIfNeeded()
        populateDownloadsSlice(into: &derived)
    }

    private func recomputePlaylistsSlice() {
        adoptBootstrapIfNeeded()
        populatePlaylistsSlice(into: &derived)
    }

    private func recomputeLocalFilesSlice() {
        adoptBootstrapIfNeeded()
        populateLocalFilesSlice(into: &derived)
    }

    private func recomputeWatchStatsSlice() {
        adoptBootstrapIfNeeded()
        populateWatchStatsSlice(into: &derived)
    }

    private func computeViewingAllowedLibrary() -> [SavedTitle] {
        guard viewingLimit.isRestricted else { return model.library }
        return model.library.filter { isAllowedByViewingLimit(metaId: $0.id) }
    }

    private func computeViewingAllowedWatching() -> [Resume] {
        guard viewingLimit.isRestricted else { return model.continueWatching }
        return model.continueWatching.filter { isAllowedByViewingLimit(metaId: $0.metaId) }
    }

    private func computeViewingAllowedHistory() -> [Resume] {
        guard viewingLimit.isRestricted else { return model.watchHistory }
        return model.watchHistory.filter { isAllowedByViewingLimit(metaId: $0.metaId) }
    }

    private func computeViewingAllowedDownloads() -> [OfflineDownload] {
        guard viewingLimit.isRestricted else { return model.downloads }
        return model.downloads.filter { isAllowedByViewingLimit(metaId: $0.metaId) }
    }

    private func computeViewingAllowedLocalFiles() -> [LocalMediaFile] {
        if viewingLimit.isRestricted && viewingLimit.hideUnrated {
            return []
        }
        return model.localFiles.files
    }

    private func populateSavedSlice(into state: inout LibraryDerivedState) {
        let allowed = computeViewingAllowedLibrary()
        let query = trimmedQuery
        let filtered = allowed.filter { item in
            switch kindFilter {
            case .all: break
            case .movie: if item.kind != "movie" { return false }
            case .series: if item.kind != "series" { return false }
            }
            if !query.isEmpty {
                return item.name.localizedStandardContains(query)
            }
            return true
        }
        let sorted: [SavedTitle]
        switch sortOrder {
        case .recent, .sizeDesc:
            sorted = filtered.sorted { $0.addedAt > $1.addedAt }
        case .titleAsc:
            sorted = filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        case .titleDesc:
            sorted = filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedDescending }
        }
        state.viewingAllowedLibrary = allowed
        state.filteredSaved = sorted
        state.savedSelectableIDs = sorted.map(\.id)
        state.savedPrefetchKey = sorted.prefix(18).map(\.id).joined(separator: ",")
    }

    private func filterResumes(_ items: [Resume]) -> [Resume] {
        let query = trimmedQuery
        let filtered = items.filter { item in
            switch kindFilter {
            case .all: break
            case .movie: if item.kind != "movie" { return false }
            case .series: if item.kind != "series" { return false }
            }
            if !query.isEmpty {
                return item.name.localizedStandardContains(query)
                    || (item.episodeTitle?.localizedStandardContains(query) ?? false)
                    || (item.episodeSubtitle?.localizedStandardContains(query) ?? false)
            }
            return true
        }
        switch sortOrder {
        case .recent, .sizeDesc:
            return filtered.sorted { $0.updatedAt > $1.updatedAt }
        case .titleAsc:
            return filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        case .titleDesc:
            return filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedDescending }
        }
    }

    private func populateWatchingSlice(into state: inout LibraryDerivedState) {
        let allowed = computeViewingAllowedWatching()
        let sorted = filterResumes(allowed)
        state.viewingAllowedWatching = allowed
        state.filteredWatching = sorted
        state.watchingSelectableIDs = sorted.map(\.videoId)
        state.watchingPrefetchKey = sorted.prefix(12).map(\.videoId).joined(separator: ",")
    }

    private func populateHistorySlice(into state: inout LibraryDerivedState) {
        let allowed = computeViewingAllowedHistory()
        let sorted = filterResumes(allowed)
        state.viewingAllowedHistory = allowed
        state.filteredHistory = sorted
        state.historySelectableIDs = sorted.map(\.videoId)
        state.historyPrefetchKey = sorted.prefix(12).map(\.videoId).joined(separator: ",")
    }

    private func populatePlaylistsSlice(into state: inout LibraryDerivedState) {
        let query = trimmedQuery
        let filtered = model.playlists.filter { list in
            guard !query.isEmpty else { return true }
            if list.name.localizedStandardContains(query) {
                return true
            }
            return list.items.contains { entry in
                guard isAllowedByViewingLimit(metaId: entry.id) else { return false }
                return model.resolvedPlaylistDisplay(for: entry).name.localizedStandardContains(query)
            }
        }
        let sorted: [PlaylistRecord]
        switch sortOrder {
        case .recent, .sizeDesc:
            sorted = filtered.sorted { $0.updatedAt > $1.updatedAt }
        case .titleAsc:
            sorted = filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        case .titleDesc:
            sorted = filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedDescending }
        }
        state.filteredPlaylists = sorted
        state.playlistsSelectableIDs = sorted.map(\.id)
        state.playlistsPrefetchKey = sorted.prefix(12).map(\.id).joined(separator: ",")
    }

    private func populateDownloadsSlice(into state: inout LibraryDerivedState) {
        let allowed = computeViewingAllowedDownloads()
        let watched = model.watchedDownloadVideoIDs
        let query = trimmedQuery
        let filtered = allowed.filter { dl in
            switch downloadFilter {
            case .all: break
            case .movies: if dl.kind == "series" { return false }
            case .series: if dl.kind != "series" { return false }
            case .active: if dl.state == .done { return false }
            }
            guard !query.isEmpty else { return true }
            return dl.name.localizedStandardContains(query)
                || (dl.episodeTitle?.localizedStandardContains(query) ?? false)
                || (dl.episodeSubtitle?.localizedStandardContains(query) ?? false)
                || dl.quality.localizedStandardContains(query)
        }
        let sorted: [OfflineDownload]
        switch sortOrder {
        case .recent:
            sorted = filtered.sorted { $0.addedAt > $1.addedAt }
        case .titleAsc:
            sorted = filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        case .titleDesc:
            sorted = filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedDescending }
        case .sizeDesc:
            sorted = filtered.sorted { ($0.total ?? $0.received) > ($1.total ?? $1.received) }
        }
        let inProgress = sorted.filter { $0.state != .done }
        let completed = sorted.filter { $0.state == .done }
        let watchedCompleted = allowed.filter { $0.state == .done && watched.contains($0.id) }

        state.viewingAllowedDownloads = allowed
        state.inProgressQueueDownloads = allowed.filter { $0.state != .done }
        state.watchedCompletedDownloads = watchedCompleted
        state.watchedDownloadReclaimableBytes = watchedCompleted.reduce(Int64(0)) { $0 + Int64($1.total ?? $1.received) }
        state.filteredDownloads = sorted
        state.inProgressFilteredDownloads = inProgress
        state.completedFilteredDownloads = completed
        state.completedDownloadGroups = buildCompletedDownloadGroups(from: completed, watched: watched)
        state.downloadStorageSegments = computeDownloadStorageSegments(from: allowed)
        state.downloadsSelectableIDs = sorted.map(\.id)
        state.downloadsPrefetchKey = sorted.prefix(12).map(\.id).joined(separator: ",")
    }

    private func populateLocalFilesSlice(into state: inout LibraryDerivedState) {
        let allowed = computeViewingAllowedLocalFiles()
        let query = trimmedQuery
        let filtered = allowed.filter { file in
            guard !query.isEmpty else { return true }
            return file.name.localizedStandardContains(query)
        }
        let sorted: [LocalMediaFile]
        switch sortOrder {
        case .recent:
            sorted = filtered.sorted { $0.addedAt > $1.addedAt }
        case .titleAsc:
            sorted = filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        case .titleDesc:
            sorted = filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedDescending }
        case .sizeDesc:
            sorted = filtered.sorted { ($0.fileSize ?? 0) > ($1.fileSize ?? 0) }
        }
        state.viewingAllowedLocalFiles = allowed
        state.filteredLocalFiles = sorted
        state.localFilesSelectableIDs = sorted.map(\.id)
    }

    private func populateWatchStatsSlice(into state: inout LibraryDerivedState) {
        let stats = LibraryWatchStats.compute(
            history: computeViewingAllowedHistory(),
            watching: computeViewingAllowedWatching(),
            library: computeViewingAllowedLibrary(),
            downloadProgress: model.downloadProgressByVideo.values.filter { isAllowedByViewingLimit(metaId: $0.metaId) },
            downloads: computeViewingAllowedDownloads()
        )
        state.watchStats = stats
        state.watchStatsDurationText = LibraryWatchStats.formatDuration(stats.totalWatchedSeconds)
    }

    // MARK: - Section Router

    @ViewBuilder
    private var sectionContent: some View {
        switch section {
        case .saved:
            savedContent
        case .watching:
            resumeContent(
                filteredWatching,
                totalAllowedCount: viewingAllowedWatching.count,
                totalRawCount: model.continueWatching.count,
                isWatchingSection: true,
                emptyTitle: PolarL10n.string("apple_library.watchingEmptyTitle", defaultValue: "Nothing in progress"),
                emptyMessage: PolarL10n.string(
                    "apple_library.watchingEmptyMessage",
                    defaultValue: "Titles you start watching will appear here."
                ),
                emptyActionTitle: PolarL10n.string("apple_library.browseHome", defaultValue: "Browse Home")
            )
        case .history:
            resumeContent(
                filteredHistory,
                totalAllowedCount: viewingAllowedHistory.count,
                totalRawCount: model.watchHistory.count,
                isWatchingSection: false,
                emptyTitle: PolarL10n.string("apple_library.historyEmptyTitle", defaultValue: "Nothing watched yet"),
                emptyMessage: PolarL10n.string(
                    "apple_library.historyEmptyMessage",
                    defaultValue: "Finished movies and episodes appear here."
                ),
                emptyActionTitle: PolarL10n.string(
                    "apple_library.historyEmptyAction",
                    defaultValue: "Find Something to Watch"
                )
            )
        case .playlists:
            playlistsContent
        case .downloads:
            downloadsContent
        case .localFiles:
            localFilesContent
        }
    }

    // MARK: - My List

    @ViewBuilder
    private var savedContent: some View {
        let isLoading = (model.isSyncing && model.library.isEmpty) || (isAwaitingViewingFilter && !model.library.isEmpty)
        Group {
            if isLoading {
                PolarCardGridSkeleton(
                    count: isRegularWidth ? 12 : 9,
                    minItemWidth: isRegularWidth ? 140 : 108,
                    showTitles: displayMode == .list || cardStyle.showTitles,
                    staggerOffset: 0
                )
                .padding(.horizontal, horizontalGutter)
                .padding(.top, PolarSpacing.xs)
                .transition(.opacity)
            } else if viewingAllowedLibrary.isEmpty {
                Group {
                    if hiddenCountForCurrentSection > 0 {
                        viewingLimitFilteredEmptyState(hiddenCount: hiddenCountForCurrentSection)
                    } else {
                        PolarEmptyState(
                            art: .shelf,
                            title: PolarL10n.string("apple_library.savedEmptyTitle", defaultValue: "Save what you want to watch"),
                            message: PolarL10n.string(
                                "apple_library.savedEmptyMessage",
                                defaultValue: "Keep track of the shows and movies you want to watch next."
                            ),
                            actionTitle: PolarL10n.string(
                                "apple_library.savedEmptyAction",
                                defaultValue: "Browse to Add to My List"
                            )
                        ) {
                            model.selectedTab = .home
                        }
                        .padding(.top, 28)
                    }
                }
                .transition(.opacity)
            } else if filteredSaved.isEmpty {
                noMatchesView
                    .transition(.opacity)
            } else if displayMode == .list {
                centeredListContainer {
                    LazyVStack(spacing: 10) {
                        ForEach(filteredSaved, id: \.id) { saved in
                            savedListRow(saved)
                        }
                        if hiddenCountForCurrentSection > 0 {
                            viewingLimitFootnote(hiddenCount: hiddenCountForCurrentSection)
                        }
                    }
                }
                .padding(.horizontal, horizontalGutter)
                .padding(.vertical, PolarSpacing.sm)
                .transition(.opacity)
            } else {
                VStack(alignment: .leading, spacing: PolarSpacing.md) {
                    LazyVGrid(columns: posterColumns, spacing: isRegularWidth ? 18 : 14) {
                        ForEach(filteredSaved, id: \.id) { saved in
                            let card = saved.asCard
                            if isSelecting {
                                selectablePosterCard(id: saved.id, card: card)
                            } else {
                                TitleDrawerButton(
                                    card: card,
                                    imageURL: card.poster ?? card.background,
                                    cornerRadius: PolarRadii.poster
                                ) {
                                    PosterCard(card: card, isSaved: false)
                                }
                                .contextMenu {
                                    savedContextMenu(saved)
                                }
                            }
                        }
                    }
                    if hiddenCountForCurrentSection > 0 {
                        viewingLimitFootnote(hiddenCount: hiddenCountForCurrentSection)
                    }
                }
                .padding(.horizontal, horizontalGutter)
                .padding(.vertical, PolarSpacing.sm)
                .transition(.opacity)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: isLoading)
    }

    /// Poster selection tile matching desktop `.selectable[data-selected]` (`scale 0.94`, 24pt top-right badge)
    /// and reporting its live artwork frame for the parabolic trash-throw animation.
    private func selectablePosterCard(id: String, card: Card) -> some View {
        let selected = selectedIDs.contains(id)
        return Button {
            toggleSelection(id)
        } label: {
            VStack(alignment: .leading, spacing: 6) {
                ZStack(alignment: .topTrailing) {
                    PosterCard(card: card, isSaved: false, showCaption: false)
                        .polarTrashSource(id: id, active: isSelecting)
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
        .polarTrashItemVisibility(id: id, flownIDs: trashHiddenFlownIDs, fadedIDs: trashFadedOtherIDs)
        .accessibilityLabel(card.name)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func savedListRow(_ saved: SavedTitle) -> some View {
        let card = saved.asCard
        let selected = selectedIDs.contains(saved.id)
        let content = HStack(spacing: 12) {
            if isSelecting {
                selectionCheckbox(id: saved.id)
            }
            PolarImage(url: card.poster, maxPixelSize: 180)
                .frame(width: 44, height: 66)
                .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                .polarTrashSource(id: saved.id, active: isSelecting)
                .scaleEffect(isSelecting && selected && !reduceMotion ? 0.94 : 1.0)
                .animation(
                    reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.24),
                    value: selected
                )
                .polarTrashItemVisibility(
                    id: saved.id,
                    flownIDs: trashHiddenFlownIDs,
                    fadedIDs: trashFadedOtherIDs
                )
            VStack(alignment: .leading, spacing: 3) {
                Text(saved.name)
                    .polarText(.headline)
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(2)
                Text(saved.kind == "series" ? L10n.Media.series : L10n.Media.movie)
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            Spacer()
            if !isSelecting {
                Image(systemName: "chevron.forward")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
        }
        .padding(10)
        .frame(minHeight: 58)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                .strokeBorder(isSelecting && selected ? accent : PolarColors.hairline, lineWidth: isSelecting && selected ? 1.5 : 0.5)
        )

        return Group {
            if isSelecting {
                Button {
                    toggleSelection(saved.id)
                } label: {
                    content
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            } else {
                TitleDrawerButton(card: card, imageURL: card.poster, cornerRadius: PolarRadii.poster) {
                    content
                }
                .contextMenu {
                    savedContextMenu(saved)
                }
            }
        }
    }

    @ViewBuilder
    private func savedContextMenu(_ saved: SavedTitle) -> some View {
        let card = saved.asCard
        if let drawer {
            Button {
                drawer.open(card: card)
            } label: {
                Label(
                    card.kind == "series"
                        ? PolarL10n.string("apple_library.goToShow", defaultValue: "Go to Show")
                        : PolarL10n.string("apple_library.goToMovie", defaultValue: "Go to Movie"),
                    systemImage: "info.circle"
                )
            }
        }

        if card.kind == "movie" {
            let watched = isMovieMarkedWatched(card.id)
            Button {
                toggleMovieWatchedWithUndo(card: card, currentlyWatched: watched)
            } label: {
                Label(
                    watched ? L10n.Detail.markUnwatched : L10n.Detail.markWatched,
                    systemImage: watched ? "arrow.uturn.backward.circle" : "checkmark.circle"
                )
            }
        }

        Button {
            playlistPickerTarget = CardSheetTarget(card: card)
        } label: {
            Label(
                PolarL10n.string("apple_library.addToPlaylistEllipsis", defaultValue: "Add to Playlist…"),
                systemImage: "text.badge.plus"
            )
        }

        ShareLink(item: shareSummaryText(for: card)) {
            Label(PolarL10n.string("apple_library.share", defaultValue: "Share"), systemImage: "square.and.arrow.up")
        }

        Button {
            enterSelectionMode(initialID: saved.id)
        } label: {
            Label(
                PolarL10n.string("apple_library.selectItems", defaultValue: "Select Items"),
                systemImage: "checkmark.circle"
            )
        }

        Divider()

        Button(role: .destructive) {
            removeFromMyListWithUndo(card)
        } label: {
            Label(
                PolarL10n.string("apple_library.removeFromMyList", defaultValue: "Remove from My List"),
                systemImage: "bookmark.slash"
            )
        }
    }

    // MARK: - Watching / Watched

    @ViewBuilder
    private func resumeContent(
        _ items: [Resume],
        totalAllowedCount: Int,
        totalRawCount: Int,
        isWatchingSection: Bool,
        emptyTitle: String,
        emptyMessage: String,
        emptyActionTitle: String
    ) -> some View {
        let isLoading = (model.isSyncing && totalRawCount == 0) || (isAwaitingViewingFilter && totalRawCount > 0)
        Group {
            if isLoading {
                PolarCardGridSkeleton(
                    count: isRegularWidth ? 12 : 9,
                    minItemWidth: isRegularWidth ? 140 : 108,
                    showTitles: displayMode == .list,
                    staggerOffset: 0
                )
                .padding(.horizontal, horizontalGutter)
                .padding(.top, PolarSpacing.xs)
                .transition(.opacity)
            } else if totalAllowedCount == 0 {
                Group {
                    if hiddenCountForCurrentSection > 0 {
                        viewingLimitFilteredEmptyState(hiddenCount: hiddenCountForCurrentSection)
                    } else {
                        PolarEmptyState(
                            art: .tv,
                            title: emptyTitle,
                            message: emptyMessage,
                            actionTitle: emptyActionTitle
                        ) {
                            model.selectedTab = .home
                        }
                        .padding(.top, 28)
                    }
                }
                .transition(.opacity)
            } else if items.isEmpty {
                noMatchesView
                    .transition(.opacity)
            } else if displayMode == .list {
                centeredListContainer {
                    LazyVStack(spacing: 10) {
                        ForEach(items, id: \.videoId) { item in
                            resumeListRow(item, isWatchingSection: isWatchingSection)
                        }
                        if hiddenCountForCurrentSection > 0 {
                            viewingLimitFootnote(hiddenCount: hiddenCountForCurrentSection)
                        }
                    }
                }
                .padding(.horizontal, horizontalGutter)
                .padding(.vertical, PolarSpacing.sm)
                .transition(.opacity)
            } else {
                VStack(alignment: .leading, spacing: PolarSpacing.md) {
                    LazyVGrid(columns: landscapeColumns, spacing: isRegularWidth ? 18 : 16) {
                        ForEach(items, id: \.videoId) { item in
                            LibraryWatchingCard(
                                item: item,
                                model: model,
                                isWatchingSection: isWatchingSection,
                                isSelecting: isSelecting,
                                isSelected: isSelecting && selectedIDs.contains(item.videoId),
                                onToggleSelect: { toggleSelection(item.videoId) }
                            ) {
                                resumeContextMenu(item, isWatchingSection: isWatchingSection)
                            }
                            .polarTrashItemVisibility(
                                id: item.videoId,
                                flownIDs: trashHiddenFlownIDs,
                                fadedIDs: trashFadedOtherIDs
                            )
                        }
                    }
                    if hiddenCountForCurrentSection > 0 {
                        viewingLimitFootnote(hiddenCount: hiddenCountForCurrentSection)
                    }
                }
                .padding(.horizontal, horizontalGutter)
                .padding(.vertical, PolarSpacing.sm)
                .transition(.opacity)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: isLoading)
    }

    private func resumeListRow(_ item: Resume, isWatchingSection: Bool) -> some View {
        let subtitle = resumeSubtitle(item, isWatchingSection: isWatchingSection)
        let selected = selectedIDs.contains(item.videoId)
        let rowBody = HStack(spacing: 12) {
            if isSelecting {
                selectionCheckbox(id: item.videoId)
            }
            PolarImage(url: item.background ?? item.poster, maxPixelSize: 260)
                .frame(width: 96, height: 54)
                .clipShape(RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous))
                .polarTrashSource(id: item.videoId, active: isSelecting)
                .scaleEffect(isSelecting && selected && !reduceMotion ? 0.94 : 1.0)
                .animation(
                    reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.24),
                    value: selected
                )
                .polarTrashItemVisibility(
                    id: item.videoId,
                    flownIDs: trashHiddenFlownIDs,
                    fadedIDs: trashFadedOtherIDs
                )
            VStack(alignment: .leading, spacing: 4) {
                Text(item.name)
                    .polarText(.headline)
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                if let subtitle {
                    Text(subtitle)
                        .font(.polar(.caption).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                }
                if isWatchingSection && item.progressFraction > 0 {
                    ProgressView(value: item.progressFraction)
                        .tint(accent)
                }
            }
            Spacer(minLength: 4)
            if !isSelecting {
                Image(systemName: "chevron.forward")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
        }
        .padding(10)
        .frame(minHeight: 62)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                .strokeBorder(isSelecting && selected ? accent : PolarColors.hairline, lineWidth: isSelecting && selected ? 1.5 : 0.5)
        )

        return Group {
            if isSelecting {
                Button {
                    toggleSelection(item.videoId)
                } label: {
                    rowBody
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            } else {
                TitleDrawerButton(
                    card: item.asCard,
                    imageURL: item.background ?? item.poster,
                    cornerRadius: PolarRadii.episodeStill,
                    initialSeason: item.season.map(Int.init),
                    initialEpisode: item.episode.map(Int.init),
                    initialVideoId: item.videoId
                ) {
                    rowBody
                }
                .contextMenu {
                    resumeContextMenu(item, isWatchingSection: isWatchingSection)
                }
            }
        }
    }

    /// Clean unified context menu aligned with `CardContextMenu` order — zero duplicate Playlist or contradictory Watched items.
    @ViewBuilder
    private func resumeContextMenu(_ item: Resume, isWatchingSection: Bool) -> some View {
        let card = item.asCard
        let saved = model.isSaved(card.id)
        let isFinished = !isWatchingSection
            && ((item.duration > 0 && item.progressFraction >= watchedThreshold)
                || (item.duration > 0 && item.position >= item.duration))

        if let drawer {
            Button {
                drawer.open(
                    card: card,
                    initialSeason: item.season.map(Int.init),
                    initialEpisode: item.episode.map(Int.init),
                    initialVideoId: item.videoId
                )
            } label: {
                Label(
                    card.kind == "series"
                        ? PolarL10n.string("apple_library.goToShow", defaultValue: "Go to Show")
                        : PolarL10n.string("apple_library.goToMovie", defaultValue: "Go to Movie"),
                    systemImage: "info.circle"
                )
            }
        }

        Button {
            if saved {
                removeFromMyListWithUndo(card)
            } else {
                model.toggleLibrary(card: card)
                feedbackCount += 1
                polarToast?.show(
                    PolarL10n.string("apple_library.toastAddedToMyList", defaultValue: "Added to My List"),
                    tone: .success
                )
            }
        } label: {
            Label(
                saved
                    ? PolarL10n.string("apple_library.removeFromMyList", defaultValue: "Remove from My List")
                    : PolarL10n.string("apple_library.addToMyList", defaultValue: "Add to My List"),
                systemImage: saved ? "bookmark.slash" : "bookmark"
            )
        }

        if isFinished {
            Button {
                markResumeUnwatchedWithUndo(item)
            } label: {
                Label(L10n.Detail.markUnwatched, systemImage: "arrow.uturn.backward.circle")
            }
        } else {
            Button {
                markResumeWatchedWithUndo(item)
            } label: {
                Label(L10n.Detail.markWatched, systemImage: "checkmark.circle")
            }
        }

        Button {
            playlistPickerTarget = CardSheetTarget(card: card)
        } label: {
            Label(
                PolarL10n.string("apple_library.addToPlaylistEllipsis", defaultValue: "Add to Playlist…"),
                systemImage: "text.badge.plus"
            )
        }

        ShareLink(item: shareSummaryText(for: card)) {
            Label(PolarL10n.string("apple_library.share", defaultValue: "Share"), systemImage: "square.and.arrow.up")
        }

        Button {
            enterSelectionMode(initialID: item.videoId)
        } label: {
            Label(
                PolarL10n.string("apple_library.selectItems", defaultValue: "Select Items"),
                systemImage: "checkmark.circle"
            )
        }

        if isWatchingSection {
            Divider()
            Button(role: .destructive) {
                removeFromContinueWatchingWithUndo(item)
            } label: {
                Label(
                    PolarL10n.string(
                        "apple_library.removeFromContinueWatching",
                        defaultValue: "Remove from Continue Watching"
                    ),
                    systemImage: "xmark.circle"
                )
            }
        }
    }

    private func resumeSubtitle(_ item: Resume, isWatchingSection: Bool) -> String? {
        var parts: [String] = []
        if let ep = item.episodeSubtitle {
            parts.append(ep)
        }
        if isWatchingSection && item.duration > 0 {
            let remaining = max(0, item.duration - item.position)
            if remaining >= 60 {
                parts.append(L10n.Player.timeLeft(time: PolarL10n.shared.formatDuration(remaining)))
            } else if remaining > 0 {
                parts.append(PolarL10n.string("apple_library.lessThanMinuteLeft", defaultValue: "<1m left"))
            }
        } else if !isWatchingSection {
            let isDone = (item.duration > 0 && item.progressFraction >= watchedThreshold)
                || (item.duration > 0 && item.position >= item.duration)
            if isDone {
                parts.append(PolarL10n.string("apple_library.watched", defaultValue: "Watched"))
            }
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    // MARK: - Playlists

    private func hydratedEntries(for playlist: PlaylistRecord) -> [PlaylistEntry] {
        playlist.items.compactMap { entry in
            guard isAllowedByViewingLimit(metaId: entry.id) else { return nil }
            let resolved = model.resolvedPlaylistDisplay(for: entry)
            return PlaylistEntry(
                id: resolved.id,
                kind: resolved.kind,
                name: resolved.name,
                poster: resolved.poster
            )
        }
    }

    private var playlistsContent: some View {
        let isLoading = model.isSyncing && model.playlists.isEmpty
        return VStack(alignment: .leading, spacing: PolarSpacing.md) {
            if isLoading {
                PolarCardGridSkeleton(
                    count: isRegularWidth ? 8 : 6,
                    minItemWidth: isRegularWidth ? 140 : 108,
                    showTitles: true,
                    staggerOffset: 0
                )
                .padding(.horizontal, horizontalGutter)
                .padding(.top, PolarSpacing.xs)
                .transition(.opacity)
            } else {
                Group {
                    if !model.playlists.isEmpty {
                        centeredListContainer {
                            HStack {
                                Text(
                                    PolarL10n.format(
                                        "apple_library.playlistCount",
                                        defaultValue: "%1$lld Playlists",
                                        Int64(model.playlists.count)
                                    )
                                )
                                .font(.polar(.subheadline, weight: .medium).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                                Spacer()
                                Button {
                                    pendingBatchPlaylistCards = []
                                    showingNewPlaylist = true
                                } label: {
                                    Label(L10n.Library.newPlaylist, systemImage: "plus")
                                }
                                .buttonStyle(PolarPrimaryPillButtonStyle())
                                .disabled(model.playlists.count >= 100)
                            }
                        }
                        .padding(.horizontal, horizontalGutter)
                        .padding(.top, PolarSpacing.xxs)
                    }

                    if let playlistError {
                        centeredListContainer {
                            inlineErrorBanner(playlistError) { self.playlistError = nil }
                        }
                        .padding(.horizontal, horizontalGutter)
                    }

                    if model.playlists.isEmpty {
                        PolarEmptyState(
                            art: .cards,
                            title: PolarL10n.string("apple_library.playlistsEmptyTitle", defaultValue: "Make your first playlist"),
                            message: PolarL10n.string(
                                "apple_library.playlistsEmptyMessage",
                                defaultValue: "Put titles together in your own order, to watch or share."
                            ),
                            actionTitle: PolarL10n.string("apple_library.createPlaylist", defaultValue: "Create Playlist"),
                            actionIcon: "plus"
                        ) {
                            pendingBatchPlaylistCards = []
                            showingNewPlaylist = true
                        }
                        .padding(.top, 28)
                    } else if filteredPlaylists.isEmpty {
                        noMatchesView
                    } else if displayMode == .grid {
                        LazyVGrid(columns: playlistGridColumns, spacing: isRegularWidth ? 18 : 14) {
                            ForEach(filteredPlaylists, id: \.id) { playlist in
                                playlistGridTile(playlist)
                            }
                        }
                        .padding(.horizontal, horizontalGutter)
                    } else {
                        centeredListContainer {
                            LazyVStack(spacing: 10) {
                                ForEach(filteredPlaylists, id: \.id) { playlist in
                                    playlistRow(playlist)
                                }
                            }
                        }
                        .padding(.horizontal, horizontalGutter)
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: isLoading)
        .padding(.bottom, PolarSpacing.xl)
    }

    private func playlistGridTile(_ playlist: PlaylistRecord) -> some View {
        let entries = hydratedEntries(for: playlist)
        let selected = selectedIDs.contains(playlist.id)
        let tileBody = VStack(alignment: .leading, spacing: 8) {
            ZStack(alignment: .topTrailing) {
                GeometryReader { geo in
                    let side = max(44, floor(geo.size.width))
                    PlaylistCoverCollage(items: entries, size: side, cornerRadius: PolarRadii.card)
                }
                .aspectRatio(1, contentMode: .fit)
                .polarTrashSource(id: playlist.id, active: isSelecting)
                .scaleEffect(isSelecting && selected && !reduceMotion ? 0.94 : 1.0)
                .animation(
                    reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.24),
                    value: selected
                )

                if isSelecting {
                    PolarSelectCheckBadge(selected: selected)
                        .padding(8)
                }
            }

            VStack(alignment: .leading, spacing: 2) {
                Text(playlist.name)
                    .polarText(.headline)
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                Text(playlistSummaryText(entries))
                    .font(.polar(.caption).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineLimit(1)
            }
        }

        return Group {
            if isSelecting {
                Button {
                    toggleSelection(playlist.id)
                } label: {
                    tileBody
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(playlist.name), \(playlistSummaryText(entries))")
                .accessibilityAddTraits(selected ? .isSelected : [])
            } else {
                NavigationLink(value: playlist) {
                    tileBody
                }
                .buttonStyle(.plain)
                .contextMenu {
                    playlistContextMenu(playlist, hydrated: entries)
                }
            }
        }
        .polarTrashItemVisibility(id: playlist.id, flownIDs: trashHiddenFlownIDs, fadedIDs: trashFadedOtherIDs)
    }

    private func playlistRow(_ playlist: PlaylistRecord) -> some View {
        let entries = hydratedEntries(for: playlist)
        let selected = selectedIDs.contains(playlist.id)
        let rowContent = HStack(spacing: 12) {
            if isSelecting {
                selectionCheckbox(id: playlist.id)
            }
            PlaylistCoverCollage(items: entries, size: 58, cornerRadius: PolarRadii.episodeStill)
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
                Text(playlistSummaryText(entries))
                    .font(.polar(.caption).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            Spacer()
            if !isSelecting {
                Menu {
                    playlistContextMenu(playlist, hydrated: entries)
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(
                    PolarL10n.format("apple_library.optionsForNamedA11y", defaultValue: "Options for %1$@", playlist.name)
                )

                Image(systemName: "chevron.forward")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
        }
        .padding(12)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                .strokeBorder(isSelecting && selected ? accent : PolarColors.hairline, lineWidth: isSelecting && selected ? 1.5 : 0.5)
        )

        return Group {
            if isSelecting {
                Button {
                    toggleSelection(playlist.id)
                } label: {
                    rowContent
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            } else {
                NavigationLink(value: playlist) {
                    rowContent
                }
                .buttonStyle(.plain)
                .contextMenu {
                    playlistContextMenu(playlist, hydrated: entries)
                }
            }
        }
    }

    @ViewBuilder
    private func playlistContextMenu(_ playlist: PlaylistRecord, hydrated: [PlaylistEntry]) -> some View {
        Button {
            renamePlaylistText = playlist.name
            renamingPlaylist = playlist
        } label: {
            Label(
                PolarL10n.string("apple_library.renamePlaylist", defaultValue: "Rename Playlist"),
                systemImage: "pencil"
            )
        }

        if !hydrated.isEmpty {
            ShareLink(item: playlistShareText(name: playlist.name, items: hydrated)) {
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
            playlistToDelete = playlist
        } label: {
            Label(
                PolarL10n.string("apple_library.deletePlaylist", defaultValue: "Delete Playlist"),
                systemImage: "trash"
            )
        }
    }

    private func playlistShareText(name: String, items: [PlaylistEntry]) -> String {
        let lines = items.enumerated().map { idx, item in
            "\(idx + 1). \(item.name ?? item.id)"
        }
        return ([name] + lines).joined(separator: "\n")
    }

    // MARK: - Offline Downloads

    private func computeDownloadStorageSegments(from allowedDownloads: [OfflineDownload]) -> [DownloadStorageSegment] {
        let completed = allowedDownloads.filter { $0.state == .done }
        let grouped = Dictionary(grouping: completed, by: \.metaId)
        var totals: [(metaId: String, name: String, bytes: Int64, count: Int)] = []
        var grandTotal: Int64 = 0
        for (metaId, items) in grouped {
            let bytes = items.reduce(Int64(0)) { $0 + Int64($1.total ?? $1.received) }
            guard bytes > 0 else { continue }
            grandTotal += bytes
            totals.append((metaId: metaId, name: items[0].name, bytes: bytes, count: items.count))
        }
        guard totals.count >= 2, grandTotal > 0 else { return [] }
        totals.sort { $0.bytes > $1.bytes }

        var segments: [DownloadStorageSegment] = []
        let top = totals.prefix(4)
        for item in top {
            segments.append(
                DownloadStorageSegment(
                    id: item.metaId,
                    metaId: item.metaId,
                    name: item.name,
                    bytes: item.bytes,
                    share: Double(item.bytes) / Double(grandTotal),
                    itemCount: item.count,
                    isOther: false
                )
            )
        }
        let rest = totals.dropFirst(4)
        if !rest.isEmpty {
            let otherBytes = rest.reduce(Int64(0)) { $0 + $1.bytes }
            let otherItems = rest.reduce(0) { $0 + $1.count }
            segments.append(
                DownloadStorageSegment(
                    id: "__other__",
                    metaId: nil,
                    name: PolarL10n.format("apple_library.storageOtherCount", defaultValue: "Other (%1$lld)", Int64(rest.count)),
                    bytes: otherBytes,
                    share: Double(otherBytes) / Double(grandTotal),
                    itemCount: otherItems,
                    isOther: true
                )
            )
        }
        return segments
    }

    private func buildCompletedDownloadGroups(
        from completed: [OfflineDownload],
        watched: Set<String>
    ) -> [DownloadTitleGroup] {
        let byMeta = Dictionary(grouping: completed, by: \.metaId)
        let groups: [DownloadTitleGroup] = byMeta.map { metaId, items in
            let first = items[0]
            let bySeason = Dictionary(grouping: items, by: \.season)
            let sortedSeasons: [DownloadSeasonGroup] = bySeason.map { season, eps in
                let sortedEps = eps.sorted { a, b in
                    let ea = a.episode ?? UInt32.max
                    let eb = b.episode ?? UInt32.max
                    if ea != eb { return ea < eb }
                    return a.addedAt < b.addedAt
                }
                return DownloadSeasonGroup(season: season, episodes: sortedEps)
            }.sorted { ($0.season ?? UInt32.max) < ($1.season ?? UInt32.max) }

            let totalBytes = items.reduce(Int64(0)) { $0 + Int64($1.total ?? $1.received) }
            let latest = items.map(\.addedAt).max() ?? 0
            let watchedCount = items.filter { watched.contains($0.id) }.count
            return DownloadTitleGroup(
                metaId: metaId,
                kind: first.kind,
                name: first.name,
                poster: first.poster,
                background: first.background,
                items: items,
                seasons: sortedSeasons,
                totalBytes: totalBytes,
                latestAddedAt: latest,
                watchedCount: watchedCount
            )
        }

        switch sortOrder {
        case .recent:
            return groups.sorted { $0.latestAddedAt > $1.latestAddedAt }
        case .titleAsc:
            return groups.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        case .titleDesc:
            return groups.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedDescending }
        case .sizeDesc:
            return groups.sorted { $0.totalBytes > $1.totalBytes }
        }
    }

    private var downloadsContent: some View {
        let inProgress = activeDerived.inProgressFilteredDownloads
        let completed = activeDerived.completedFilteredDownloads
        let completedGroups = activeDerived.completedDownloadGroups
        let segments = activeDerived.downloadStorageSegments
        let isLoading = isAwaitingViewingFilter && !model.downloads.isEmpty

        return VStack(alignment: .leading, spacing: PolarSpacing.md) {
            if isLoading {
                PolarCardGridSkeleton(
                    count: isRegularWidth ? 8 : 6,
                    minItemWidth: isRegularWidth ? 140 : 108,
                    showTitles: true,
                    staggerOffset: 0
                )
                .padding(.horizontal, horizontalGutter)
                .transition(.opacity)
            } else if viewingAllowedDownloads.isEmpty {
                Group {
                    if hiddenCountForCurrentSection > 0 {
                        viewingLimitFilteredEmptyState(hiddenCount: hiddenCountForCurrentSection)
                    } else {
                        PolarEmptyState(
                            art: .box,
                            title: PolarL10n.string("apple_library.downloadsEmptyTitle", defaultValue: "No Offline Downloads"),
                            message: PolarL10n.string(
                                "apple_library.downloadsEmptyMessage",
                                defaultValue: "Download movies or episodes from any title's Sources sheet to watch offline in Airplane Mode."
                            ),
                            actionTitle: PolarL10n.string("apple_library.browseHome", defaultValue: "Browse Home")
                        ) {
                            model.selectedTab = .home
                        }
                        .padding(.top, 28)
                    }
                }
                .transition(.opacity)
            } else {
                centeredListContainer {
                    VStack(alignment: .leading, spacing: PolarSpacing.md) {
                        downloadsStorageSummaryCard(segments: segments)

                        downloadsFilterChipBar

                        if filteredDownloads.isEmpty {
                            noMatchesView
                        } else {
                            if !inProgress.isEmpty {
                                downloadsInProgressSection(inProgress)
                            }

                            if !completedGroups.isEmpty {
                                VStack(alignment: .leading, spacing: 10) {
                                    if !inProgress.isEmpty {
                                        Text(
                                            PolarL10n.format(
                                                "apple_library.downloadedHeadingCount",
                                                defaultValue: "Downloaded (%1$lld)",
                                                Int64(completed.count)
                                            )
                                        )
                                        .font(.polar(.subheadline, weight: .bold).monospacedDigit())
                                        .foregroundStyle(PolarColors.inkSecondary)
                                    }

                                    LazyVStack(spacing: 10) {
                                        ForEach(completedGroups) { group in
                                            if group.isGroupedSeries {
                                                downloadSeriesGroupCard(group)
                                            } else if let dl = group.items.first {
                                                downloadRow(dl, isHighlighted: focusedDownloadMetaID == group.metaId)
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        if hiddenCountForCurrentSection > 0 {
                            viewingLimitFootnote(hiddenCount: hiddenCountForCurrentSection)
                        }
                    }
                }
                .padding(.horizontal, horizontalGutter)
                .transition(.opacity)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: isLoading)
        .padding(.bottom, PolarSpacing.xl)
    }

    private func downloadsStorageSummaryCard(segments: [DownloadStorageSegment]) -> some View {
        let allowedUsedBytes = viewingAllowedDownloads.reduce(Int64(0)) { $0 + Int64($1.received) }
        let usedBytes: Int64 = viewingLimit.isRestricted
            ? allowedUsedBytes
            : Int64(model.downloadsStorage?.usedBytes ?? UInt64(max(0, allowedUsedBytes)))
        let completedCount = viewingAllowedDownloads.filter { $0.state == .done }.count
        let downloadingCount = viewingAllowedDownloads.filter { $0.state == .downloading }.count
        let pausedCount = viewingAllowedDownloads.filter { $0.state == .paused }.count
        let failedCount = viewingAllowedDownloads.filter { $0.state == .failed }.count

        var statusParts: [String] = [
            PolarL10n.format(
                "apple_library.countReadyOffline",
                defaultValue: "%1$lld ready offline",
                Int64(completedCount)
            ),
        ]
        if downloadingCount > 0 {
            statusParts.append(
                PolarL10n.format(
                    "apple_library.countDownloading",
                    defaultValue: "%1$lld downloading",
                    Int64(downloadingCount)
                )
            )
        }
        if pausedCount > 0 {
            statusParts.append(
                PolarL10n.format("apple_library.countPaused", defaultValue: "%1$lld paused", Int64(pausedCount))
            )
        }
        if failedCount > 0 {
            statusParts.append(
                PolarL10n.format("apple_library.countFailed", defaultValue: "%1$lld failed", Int64(failedCount))
            )
        }
        statusParts.append(
            PolarL10n.string("apple_library.excludedFromICloudBackup", defaultValue: "Excluded from iCloud backup")
        )

        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                PolarMonochromeIconTile("internaldrive", size: 36, cornerRadius: PolarRadii.episodeStill)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(LibraryDateFormatting.byteCount(usedBytes))
                            .font(.polar(.headline).monospacedDigit())
                            .foregroundStyle(PolarColors.ink)
                        if let free = freeDeviceBytes {
                            Text(
                                PolarL10n.format(
                                    "apple_library.storageFreeSize",
                                    defaultValue: "· %1$@ free",
                                    LibraryDateFormatting.byteCount(free)
                                )
                            )
                            .font(.polar(.caption).monospacedDigit())
                            .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }
                    Text(statusParts.joined(separator: " · "))
                        .font(.polar(.caption).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                Spacer(minLength: 0)
            }

            if !segments.isEmpty {
                storageBreakdownView(segments: segments)
            }

            if !watchedCompletedDownloads.isEmpty && !isSelecting {
                let watchedLabel: String = if watchedDownloadReclaimableBytes > 0 {
                    PolarL10n.format(
                        "apple_library.deleteAllWatchedWithSize",
                        defaultValue: "Delete All Watched (%1$lld · %2$@)",
                        Int64(watchedCompletedDownloads.count),
                        LibraryDateFormatting.byteCount(watchedDownloadReclaimableBytes)
                    )
                } else {
                    PolarL10n.format(
                        "apple_library.deleteAllWatchedCount",
                        defaultValue: "Delete All Watched (%1$lld)",
                        Int64(watchedCompletedDownloads.count)
                    )
                }
                Button(role: .destructive) {
                    confirmingDeleteWatchedDownloads = true
                } label: {
                    Label(watchedLabel, systemImage: "trash")
                        .font(.polar(.caption, weight: .semibold).monospacedDigit())
                        .foregroundStyle(PolarColors.danger)
                        .padding(.horizontal, 14)
                        .frame(minHeight: 44)
                        .background(PolarColors.danger.opacity(0.12), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 10, style: .continuous)
                                .strokeBorder(PolarColors.danger.opacity(0.26), lineWidth: 0.75)
                        )
                }
                .buttonStyle(.plain)
            }
        }
        .padding(14)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
        .padding(.top, PolarSpacing.xxs)
    }

    private func storageSegmentColor(at index: Int, isOther: Bool) -> Color {
        if isOther { return PolarColors.fill4 }
        switch index {
        case 0: return accent
        case 1: return PolarColors.ink.opacity(0.68)
        case 2: return PolarColors.ink.opacity(0.42)
        default: return PolarColors.ink.opacity(0.24)
        }
    }

    private func storageBreakdownView(segments: [DownloadStorageSegment]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            GeometryReader { geo in
                let totalGap = CGFloat(max(0, segments.count - 1)) * 2
                let availableWidth = max(0, geo.size.width - totalGap)
                HStack(spacing: 2) {
                    ForEach(Array(segments.enumerated()), id: \.element.id) { idx, seg in
                        let dimmed = focusedDownloadMetaID != nil && focusedDownloadMetaID != seg.metaId
                        RoundedRectangle(cornerRadius: 3, style: .continuous)
                            .fill(storageSegmentColor(at: idx, isOther: seg.isOther))
                            .opacity(dimmed ? 0.30 : 1.0)
                            .frame(width: max(4, availableWidth * seg.share))
                    }
                }
            }
            .frame(height: 8)
            .clipShape(Capsule())
            .accessibilityHidden(true)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(Array(segments.enumerated()), id: \.element.id) { idx, seg in
                        let isFocused = seg.metaId != nil && focusedDownloadMetaID == seg.metaId
                        let label = HStack(spacing: 6) {
                            Circle()
                                .fill(storageSegmentColor(at: idx, isOther: seg.isOther))
                                .frame(width: 7, height: 7)
                            Text(seg.name)
                                .font(.polar(.caption, weight: .medium))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                            Text(LibraryDateFormatting.byteCount(seg.bytes))
                                .font(.polar(.caption2, weight: .semibold).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                        .padding(.horizontal, 10)
                        .frame(minHeight: 36)
                        .background(
                            isFocused ? PolarColors.fill4 : PolarColors.fill2,
                            in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .strokeBorder(isFocused ? accent : PolarColors.hairline, lineWidth: isFocused ? 1 : 0.5)
                        )

                        if let metaId = seg.metaId {
                            Button {
                                if focusedDownloadMetaID == metaId {
                                    focusedDownloadMetaID = nil
                                } else {
                                    focusedDownloadMetaID = metaId
                                    collapsedDownloadShowIDs.remove(metaId)
                                    if downloadFilter != .all {
                                        downloadFilter = .all
                                    }
                                }
                                feedbackCount += 1
                            } label: {
                                label
                                    .frame(minHeight: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(isFocused ? .isSelected : [])
                        } else {
                            label
                        }
                    }
                }
            }
            .polarImmediateScrollTouches()
        }
    }

    private var downloadsFilterChipBar: some View {
        let hasMovies = viewingAllowedDownloads.contains { $0.kind != "series" }
        let hasSeries = viewingAllowedDownloads.contains { $0.kind == "series" }
        let hasActive = !inProgressQueueDownloads.isEmpty
        let available: [DownloadFilter] = DownloadFilter.allCases.filter { filter in
            switch filter {
            case .all: return true
            case .movies: return hasMovies || downloadFilter == .movies
            case .series: return hasSeries || downloadFilter == .series
            case .active: return hasActive || downloadFilter == .active
            }
        }

        return Group {
            if available.count > 1 {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(available) { filter in
                            PolarChip(filter.label, selected: downloadFilter == filter) {
                                downloadFilter = filter
                                feedbackCount += 1
                            }
                        }
                    }
                }
                .polarImmediateScrollTouches()
            }
        }
    }

    private func downloadsInProgressSection(_ inProgress: [OfflineDownload]) -> some View {
        let downloading = inProgress.filter { $0.state == .downloading }
        let paused = inProgress.filter { $0.state == .paused }
        let failed = inProgress.filter { $0.state == .failed }
        let remainingBytes = inProgress.reduce(Int64(0)) { sum, dl in
            guard let total = dl.total, total > dl.received else { return sum }
            return sum + Int64(total - dl.received)
        }

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Text(
                    PolarL10n.format(
                        "apple_library.inProgressHeadingCount",
                        defaultValue: "In Progress (%1$lld)",
                        Int64(inProgress.count)
                    )
                )
                .font(.polar(.subheadline, weight: .bold).monospacedDigit())
                .foregroundStyle(PolarColors.inkSecondary)
                if remainingBytes > 0 {
                    Text(
                        PolarL10n.format(
                            "apple_library.sizeLeft",
                            defaultValue: "· %1$@ left",
                            LibraryDateFormatting.byteCount(remainingBytes)
                        )
                    )
                    .font(.polar(.caption, weight: .medium).monospacedDigit())
                    .foregroundStyle(PolarColors.inkTertiary)
                }
                Spacer()
            }

            if !isSelecting && (!downloading.isEmpty || !paused.isEmpty || !failed.isEmpty) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        if !downloading.isEmpty {
                            PolarChip(
                                PolarL10n.string("apple_library.pauseAll", defaultValue: "Pause All"),
                                systemImage: "pause.fill",
                                selected: false
                            ) {
                                for dl in downloading { model.pauseDownload(id: dl.id) }
                                feedbackCount += 1
                            }
                        }
                        if !paused.isEmpty {
                            PolarChip(
                                PolarL10n.string("apple_library.resumeAll", defaultValue: "Resume All"),
                                systemImage: "play.fill",
                                selected: false
                            ) {
                                for dl in paused { model.resumeDownload(id: dl.id) }
                                feedbackCount += 1
                            }
                        }
                        if !failed.isEmpty {
                            PolarChip(
                                PolarL10n.format(
                                    "apple_library.retryFailedCount",
                                    defaultValue: "Retry Failed (%1$lld)",
                                    Int64(failed.count)
                                ),
                                systemImage: "arrow.clockwise",
                                selected: false
                            ) {
                                for dl in failed { model.resumeDownload(id: dl.id) }
                                feedbackCount += 1
                            }
                        }
                    }
                }
                .polarImmediateScrollTouches()
            }

            LazyVStack(spacing: 10) {
                ForEach(inProgress, id: \.id) { dl in
                    downloadRow(dl)
                }
            }
        }
    }

    private func downloadSeriesGroupCard(_ group: DownloadTitleGroup) -> some View {
        let isExpanded = !collapsedDownloadShowIDs.contains(group.metaId)
        let isFocused = focusedDownloadMetaID == group.metaId
        let sizeText = LibraryDateFormatting.byteCount(group.totalBytes)
        let episodesText = PolarL10n.format(
            "apple_library.episodesCountLower",
            defaultValue: "%1$lld episodes",
            Int64(group.items.count)
        )
        let groupIDs = Set(group.items.map(\.id))
        let selectedInGroup = selectedIDs.intersection(groupIDs).count
        let allInGroupSelected = !groupIDs.isEmpty && selectedInGroup == groupIDs.count

        let toggleExpand = {
            let apply = {
                if isExpanded {
                    collapsedDownloadShowIDs.insert(group.metaId)
                } else {
                    collapsedDownloadShowIDs.remove(group.metaId)
                }
            }
            if reduceMotion {
                apply()
            } else {
                withAnimation(PolarMotion.quick) { apply() }
            }
            feedbackCount += 1
        }

        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                Button {
                    if isSelecting {
                        if allInGroupSelected {
                            selectedIDs.subtract(groupIDs)
                        } else {
                            selectedIDs.formUnion(groupIDs)
                        }
                        feedbackCount += 1
                    } else {
                        toggleExpand()
                    }
                } label: {
                    HStack(spacing: 12) {
                        if isSelecting {
                            Image(systemName: allInGroupSelected ? "checkmark.circle.fill" : (selectedInGroup > 0 ? "minus.circle.fill" : "circle"))
                                .font(.polar(.title3))
                                .foregroundStyle(selectedInGroup > 0 ? accent : PolarColors.inkSecondary)
                        }
                        PolarImage(url: group.poster ?? group.background, maxPixelSize: 160)
                            .frame(width: 44, height: 64)
                            .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                        VStack(alignment: .leading, spacing: 3) {
                            Text(group.name)
                                .polarText(.headline)
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                            HStack(spacing: 5) {
                                Text(episodesText)
                                Text("· \(sizeText)")
                                if group.watchedCount > 0 {
                                    Text(
                                        PolarL10n.format(
                                            "apple_library.watchedCountInline",
                                            defaultValue: "· %1$lld watched",
                                            Int64(group.watchedCount)
                                        )
                                    )
                                }
                            }
                            .font(.polar(.caption).monospacedDigit())
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(1)
                        }
                        Spacer(minLength: 6)
                    }
                    .padding(.leading, 12)
                    .padding(.vertical, 12)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(
                    PolarL10n.format(
                        "apple_library.downloadGroupA11y",
                        defaultValue: "%1$@, %2$@, %3$@",
                        group.name,
                        episodesText,
                        sizeText
                    )
                )
                .accessibilityAddTraits(isSelecting && allInGroupSelected ? .isSelected : [])
                .accessibilityHint(
                    isSelecting
                        ? PolarL10n.string(
                            "apple_library.toggleAllEpisodesSelectionHint",
                            defaultValue: "Toggles selection for all episodes"
                        )
                        : (
                            isExpanded
                                ? PolarL10n.string("apple_library.collapseEpisodesHint", defaultValue: "Collapses episodes")
                                : PolarL10n.string("apple_library.expandEpisodesHint", defaultValue: "Expands episodes")
                        )
                )

                Button(action: toggleExpand) {
                    Image(systemName: isExpanded ? "chevron.down" : "chevron.forward")
                        .font(.polar(.caption, weight: .semibold))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.trailing, 4)
                .accessibilityLabel(
                    isExpanded
                        ? PolarL10n.format("apple_library.collapseNamedA11y", defaultValue: "Collapse %1$@", group.name)
                        : PolarL10n.format("apple_library.expandNamedA11y", defaultValue: "Expand %1$@", group.name)
                )
            }
            .contextMenu {
                if let drawer {
                    Button {
                        drawer.open(card: group.primaryCard)
                    } label: {
                        Label(
                            PolarL10n.string("apple_library.goToShow", defaultValue: "Go to Show"),
                            systemImage: "info.circle"
                        )
                    }
                }
                Button(role: .destructive) {
                    downloadGroupToDelete = group
                } label: {
                    Label(
                        PolarL10n.string("apple_library.deleteAllEpisodes", defaultValue: "Delete All Episodes"),
                        systemImage: "trash"
                    )
                }
            }

            if isExpanded {
                Divider()
                    .overlay(PolarColors.hairline)

                VStack(alignment: .leading, spacing: 10) {
                    ForEach(group.seasons) { seasonGroup in
                        VStack(alignment: .leading, spacing: 8) {
                            if group.seasons.count > 1 || seasonGroup.season != nil {
                                Text(seasonGroup.label)
                                    .font(.polar(.caption, weight: .semibold).monospacedDigit())
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .padding(.horizontal, 12)
                                    .padding(.top, 4)
                            }
                            ForEach(seasonGroup.episodes, id: \.id) { ep in
                                downloadRow(ep, nested: true)
                            }
                        }
                    }
                }
                .padding(.vertical, 10)
            }
        }
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                .strokeBorder(isFocused ? accent : PolarColors.hairline, lineWidth: isFocused ? 1.5 : 0.5)
        )
    }

    private func downloadRow(_ dl: OfflineDownload, nested: Bool = false, isHighlighted: Bool = false) -> some View {
        let isWatched = model.watchedDownloadVideoIDs.contains(dl.id)
        let savedPos = dl.state == .done ? model.cachedDownloadResumePosition(for: dl.id) : 0
        let selected = selectedIDs.contains(dl.id)

        let row = HStack(spacing: 12) {
            if isSelecting {
                selectionCheckbox(id: dl.id)
            }

            Button {
                if isSelecting {
                    toggleSelection(dl.id)
                } else if dl.state == .done {
                    playOfflineDownload(dl, resumeAt: savedPos)
                }
            } label: {
                HStack(spacing: 12) {
                    ZStack {
                        PolarImage(url: dl.background ?? dl.poster, maxPixelSize: 260)
                            .frame(width: 84, height: 52)
                            .clipShape(RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous))
                            .polarTrashSource(id: dl.id, active: isSelecting)
                            .scaleEffect(isSelecting && selected && !reduceMotion ? 0.94 : 1.0)
                            .animation(
                                reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.24),
                                value: selected
                            )
                        if dl.state == .done && !isSelecting {
                            Image(systemName: "play.fill")
                                .font(.polar(.caption, weight: .bold))
                                .foregroundStyle(PolarColors.onArtworkInk)
                                .padding(7)
                                .background(PolarColors.onArtworkScrim, in: Circle())
                        }
                    }
                    .polarTrashItemVisibility(
                        id: dl.id,
                        flownIDs: trashHiddenFlownIDs,
                        fadedIDs: trashFadedOtherIDs
                    )

                    VStack(alignment: .leading, spacing: 4) {
                        Text(nested ? (dl.episodeSubtitle ?? dl.name) : dl.name)
                            .polarText(.headline)
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)

                        let metaParts: [String] = [
                            nested ? nil : dl.episodeSubtitle,
                            dl.quality.isEmpty ? nil : dl.quality,
                        ].compactMap { $0 }
                        if !metaParts.isEmpty {
                            Text(metaParts.joined(separator: " · "))
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                        }

                        switch dl.state {
                        case .downloading:
                            ProgressView(value: dl.progressFraction)
                                .tint(accent)
                            let pct = dl.total.map { $0 > 0 ? " · \(LibraryDateFormatting.percent(dl.progressFraction))" : "" } ?? ""
                            Text("\(downloadBytesText(dl))\(pct)")
                                .font(.polar(.caption2).monospacedDigit())
                                .foregroundStyle(PolarColors.inkTertiary)
                        case .paused:
                            Text(
                                PolarL10n.format(
                                    "apple_library.downloadPausedBytes",
                                    defaultValue: "Paused · %1$@",
                                    downloadBytesText(dl)
                                )
                            )
                            .font(.polar(.caption2).monospacedDigit())
                            .foregroundStyle(PolarColors.warning)
                        case .done:
                            HStack(spacing: 6) {
                                if isWatched {
                                    Label(
                                        PolarL10n.string("apple_library.watched", defaultValue: "Watched"),
                                        systemImage: "checkmark.circle.fill"
                                    )
                                    .font(.polar(.caption2, weight: .semibold))
                                    .foregroundStyle(PolarColors.good)
                                } else if savedPos > 0 {
                                    Text(
                                        PolarL10n.format(
                                            "apple_library.resumeAtTime",
                                            defaultValue: "Resume %1$@",
                                            formatTimestamp(savedPos)
                                        )
                                    )
                                    .font(.polar(.caption2, weight: .semibold).monospacedDigit())
                                    .foregroundStyle(PolarColors.ink)
                                } else {
                                    Text(PolarL10n.string("apple_library.readyOffline", defaultValue: "Ready Offline"))
                                        .font(.polar(.caption2, weight: .medium))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                                Text("· \(LibraryDateFormatting.byteCount(Int64(dl.received)))")
                                    .font(.polar(.caption2).monospacedDigit())
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                        case .failed:
                            Text(
                                CoreDiagnostics.redact(
                                    dl.error ?? PolarL10n.string(
                                        "apple_library.downloadFailedFallback",
                                        defaultValue: "Download failed"
                                    )
                                )
                            )
                            .font(.polar(.caption2))
                            .foregroundStyle(PolarColors.danger)
                            .lineLimit(2)
                        }
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(isSelecting && selected ? .isSelected : [])

            if !isSelecting {
                HStack(spacing: 4) {
                    switch dl.state {
                    case .done:
                        Button {
                            playOfflineDownload(dl, resumeAt: savedPos)
                        } label: {
                            Image(systemName: "play.circle.fill")
                                .font(.polar(.title2))
                                .foregroundStyle(PolarColors.ink)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(
                            savedPos > 0
                                ? PolarL10n.format("apple_library.resumeTarget", defaultValue: "Resume %1$@", dl.name)
                                : PolarL10n.format("apple_library.playTarget", defaultValue: "Play %1$@", dl.name)
                        )
                    case .downloading:
                        Button {
                            model.pauseDownload(id: dl.id)
                            feedbackCount += 1
                        } label: {
                            Image(systemName: "pause.circle")
                                .font(.polar(.title2))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(
                            PolarL10n.format("apple_library.pauseTarget", defaultValue: "Pause %1$@", dl.name)
                        )
                    case .paused, .failed:
                        Button {
                            model.resumeDownload(id: dl.id)
                            feedbackCount += 1
                        } label: {
                            Image(systemName: "arrow.clockwise.circle")
                                .font(.polar(.title2))
                                .foregroundStyle(PolarColors.ink)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(
                            dl.state == .failed
                                ? PolarL10n.format("apple_library.retryTarget", defaultValue: "Retry %1$@", dl.name)
                                : PolarL10n.format("apple_library.resumeTarget", defaultValue: "Resume %1$@", dl.name)
                        )
                    }

                    Button {
                        downloadToDelete = dl
                    } label: {
                        Image(systemName: dl.state == .done ? "trash" : "xmark.circle")
                            .font(.polar(.body))
                            .foregroundStyle(PolarColors.inkTertiary)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(
                        dl.state == .done
                            ? PolarL10n.format("apple_library.deleteTarget", defaultValue: "Delete %1$@", dl.name)
                            : PolarL10n.format("apple_library.cancelTarget", defaultValue: "Cancel %1$@", dl.name)
                    )
                }
            }
        }

        return Group {
            if nested {
                row
                    .padding(.horizontal, 12)
                    .padding(.vertical, 4)
                    .background(
                        isSelecting && selected ? accent.opacity(0.10) : Color.clear,
                        in: RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
                    )
            } else {
                row
                    .padding(12)
                    .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                            .strokeBorder(
                                (isSelecting && selected) || isHighlighted ? accent : PolarColors.hairline,
                                lineWidth: (isSelecting && selected) || isHighlighted ? 1.5 : 0.5
                            )
                    )
            }
        }
        .contextMenu {
            if dl.state == .done {
                Button {
                    playOfflineDownload(dl, resumeAt: savedPos)
                } label: {
                    Label(
                        savedPos > 0
                            ? PolarL10n.string("apple_library.resumeOffline", defaultValue: "Resume Offline")
                            : PolarL10n.string("apple_library.playOffline", defaultValue: "Play Offline"),
                        systemImage: "play.fill"
                    )
                }
                if savedPos > 0 {
                    Button {
                        playOfflineDownload(dl, resumeAt: 0)
                    } label: {
                        Label(L10n.Detail.restart, systemImage: "arrow.counterclockwise")
                    }
                }
            } else if dl.state == .downloading {
                Button {
                    model.pauseDownload(id: dl.id)
                } label: {
                    Label(
                        PolarL10n.string("apple_library.pauseDownload", defaultValue: "Pause Download"),
                        systemImage: "pause.fill"
                    )
                }
            } else {
                Button {
                    model.resumeDownload(id: dl.id)
                } label: {
                    Label(
                        dl.state == .failed
                            ? PolarL10n.string("apple_library.retryDownload", defaultValue: "Retry Download")
                            : PolarL10n.string("apple_library.resumeDownload", defaultValue: "Resume Download"),
                        systemImage: "arrow.clockwise"
                    )
                }
            }

            if let drawer {
                Button {
                    drawer.open(
                        card: dl.asCard,
                        initialSeason: dl.season.map(Int.init),
                        initialEpisode: dl.episode.map(Int.init),
                        initialVideoId: dl.id
                    )
                } label: {
                    Label(
                        dl.kind == "series"
                            ? PolarL10n.string("apple_library.goToShow", defaultValue: "Go to Show")
                            : PolarL10n.string("apple_library.goToMovie", defaultValue: "Go to Movie"),
                        systemImage: "info.circle"
                    )
                }
            }

            Divider()

            Button(role: .destructive) {
                downloadToDelete = dl
            } label: {
                Label(
                    dl.state == .done
                        ? PolarL10n.string("apple_library.deleteDownload", defaultValue: "Delete Download")
                        : PolarL10n.string("apple_library.cancelDownload", defaultValue: "Cancel Download"),
                    systemImage: "trash"
                )
            }
        }
    }

    private func playOfflineDownload(_ dl: OfflineDownload, resumeAt: Double) {
        guard FileManager.default.fileExists(atPath: dl.file) else {
            polarToast?.show(
                PolarL10n.string(
                    "apple_library.offlineFileMissingToast",
                    defaultValue: "Offline file is missing on this device. Try downloading it again."
                ),
                tone: .warning
            )
            return
        }
        activeSecurityStop?()
        activeSecurityStop = nil
        activePlayback = dl.asPlaybackRequest(resumeAt: resumeAt)
    }

    private func downloadBytesText(_ dl: OfflineDownload) -> String {
        let rec = LibraryDateFormatting.byteCount(Int64(dl.received))
        if let total = dl.total, total > 0 {
            let tot = LibraryDateFormatting.byteCount(Int64(total))
            return "\(rec) / \(tot)"
        }
        return rec
    }

    private func formatTimestamp(_ seconds: Double) -> String {
        let total = max(0, Int(seconds.rounded()))
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 {
            return String(format: "%d:%02d:%02d", h, m, s)
        }
        return String(format: "%d:%02d", m, s)
    }

    // MARK: - Local Files

    private var localFilesContent: some View {
        VStack(alignment: .leading, spacing: PolarSpacing.md) {
            if viewingAllowedLocalFiles.isEmpty {
                if hiddenCountForCurrentSection > 0 {
                    viewingLimitFilteredEmptyState(hiddenCount: hiddenCountForCurrentSection)
                } else {
                    PolarEmptyState(
                        art: .box,
                        title: PolarL10n.string("apple_library.localFilesEmptyTitle", defaultValue: "No Local Files Added"),
                        message: PolarL10n.string(
                            "apple_library.localFilesEmptyMessage",
                            defaultValue: "Pick any video file from the iOS Files app or external storage to play directly in PolarPlayer."
                        ),
                        actionTitle: PolarL10n.string("apple_library.importVideoFiles", defaultValue: "Import Video Files"),
                        actionIcon: "folder.badge.plus"
                    ) {
                        showingFileImporter = true
                    }
                    .padding(.top, 28)
                }
            } else {
                centeredListContainer {
                    VStack(alignment: .leading, spacing: PolarSpacing.md) {
                        HStack {
                            Text(
                                PolarL10n.format(
                                    "apple_library.localFilesCount",
                                    defaultValue: "%1$lld Local Files",
                                    Int64(viewingAllowedLocalFiles.count)
                                )
                            )
                            .font(.polar(.subheadline, weight: .medium).monospacedDigit())
                            .foregroundStyle(PolarColors.inkSecondary)
                            Spacer()
                            Button {
                                showingFileImporter = true
                            } label: {
                                Label(
                                    PolarL10n.string("apple_library.importAction", defaultValue: "Import"),
                                    systemImage: "folder.badge.plus"
                                )
                            }
                            .buttonStyle(PolarPrimaryPillButtonStyle())
                        }
                        .padding(.top, PolarSpacing.xxs)

                        if let localFileError {
                            inlineErrorBanner(localFileError) { self.localFileError = nil }
                        }

                        if filteredLocalFiles.isEmpty {
                            noMatchesView
                        } else {
                            LazyVStack(spacing: 10) {
                                ForEach(filteredLocalFiles) { file in
                                    LocalFileRowView(
                                        file: file,
                                        model: model,
                                        isSelecting: isSelecting,
                                        isSelected: isSelecting && selectedIDs.contains(file.id),
                                        accent: accent,
                                        trashHiddenFlownIDs: trashHiddenFlownIDs,
                                        trashFadedOtherIDs: trashFadedOtherIDs,
                                        onPlay: { resume in
                                            playLocalFile(file, fromBeginning: !resume)
                                        },
                                        onToggleSelect: {
                                            toggleSelection(file.id)
                                        },
                                        onRename: {
                                            renameLocalFileText = file.name
                                            localFileToRename = file
                                        },
                                        onRemove: {
                                            localFileToRemove = file
                                        }
                                    )
                                }
                            }
                        }
                    }
                }
                .padding(.horizontal, horizontalGutter)
            }
        }
        .padding(.bottom, PolarSpacing.xl)
    }

    private func playLocalFile(_ file: LocalMediaFile, fromBeginning: Bool) {
        guard let resolved = model.localFiles.resolvePlayableURL(for: file) else {
            localFileError = PolarL10n.format(
                "apple_library.localFileReimportError",
                defaultValue: "Couldn't access \"%1$@\". Re-import it from Files.",
                file.name
            )
            return
        }
        let resumeAt: Double
        if fromBeginning {
            resumeAt = 0
        } else {
            let localId = "local:\(file.id)"
            let fromCore = model.progressForVideo(metaId: localId, videoId: localId)
            if fromCore > 5 {
                resumeAt = fromCore
            } else if let match = model.continueWatching.first(where: { $0.videoId == localId }),
                      match.position > 5 && match.progressFraction < watchedThreshold {
                resumeAt = match.position
            } else {
                resumeAt = 0
            }
        }
        activeSecurityStop?()
        activeSecurityStop = resolved.stopAccess
        activePlayback = file.asPlaybackRequest(resolvedURL: resolved.url, resumeAt: resumeAt)
    }

    // MARK: - Selection, Batch Glass Bar & Mutations

    private var batchSelectionBar: some View {
        let count = selectedIDs.count
        let disabled = count == 0
        let batchShape = RoundedRectangle(cornerRadius: 18, style: .continuous)

        return centeredListContainer {
            HStack(spacing: 10) {
                Text(
                    count == 0
                        ? PolarL10n.string("apple_library.selectItemsLower", defaultValue: "Select items")
                        : PolarL10n.format("apple_library.selectedCountLower", defaultValue: "%1$lld selected", Int64(count))
                )
                .font(.polar(.subheadline, weight: .semibold).monospacedDigit())
                .foregroundStyle(PolarColors.ink)
                .lineLimit(1)

                Spacer(minLength: 6)

                if section == .saved {
                    batchAddToPlaylistControl(disabled: disabled)

                    let selectedMovies = filteredSaved.filter { selectedIDs.contains($0.id) && $0.kind == "movie" }
                    if !selectedMovies.isEmpty {
                        Button {
                            markBatchMoviesWatched(selectedMovies)
                        } label: {
                            Image(systemName: "checkmark.circle")
                                .font(.polar(.body, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(
                            PolarL10n.string(
                                "apple_library.markSelectedMoviesWatchedA11y",
                                defaultValue: "Mark selected movies watched"
                            )
                        )
                    }
                } else if section == .watching {
                    Button {
                        markBatchWatchingWatched()
                    } label: {
                        Label(
                            PolarL10n.string("apple_library.watched", defaultValue: "Watched"),
                            systemImage: "checkmark.circle"
                        )
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(disabled ? PolarColors.inkTertiary : PolarColors.ink)
                        .padding(.horizontal, 12)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(disabled)
                }

                Button(role: .destructive) {
                    launchBatchTrashConfirmation()
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: section == .history ? "arrow.uturn.backward.circle" : "trash")
                        Text(batchDeleteShortLabel)
                    }
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(disabled ? PolarColors.inkTertiary : PolarColors.danger)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 44)
                    .background(
                        (disabled ? PolarColors.fill2 : PolarColors.danger.opacity(0.14)),
                        in: Capsule()
                    )
                }
                .buttonStyle(.plain)
                .disabled(disabled)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            .polarGlass(in: batchShape)
            .shadow(color: Color.black.opacity(0.24), radius: 14, y: 6)
        }
        .padding(.horizontal, horizontalGutter)
        .padding(.vertical, 8)
        .opacity(trashRequest == nil ? 1 : 0)
        .offset(y: trashRequest == nil || reduceMotion ? 0 : 8)
        .allowsHitTesting(trashRequest == nil)
        .animation(
            reduceMotion ? PolarMotion.reduced : .timingCurve(0.23, 1, 0.32, 1, duration: 0.16),
            value: trashRequest != nil
        )
    }

    @ViewBuilder
    private func batchAddToPlaylistControl(disabled: Bool) -> some View {
        let selectedCards = filteredSaved.filter { selectedIDs.contains($0.id) }.map(\.asCard)
        if selectedCards.count == 1, let single = selectedCards.first {
            Button {
                playlistPickerTarget = CardSheetTarget(card: single)
            } label: {
                Image(systemName: "text.badge.plus")
                    .font(.polar(.body, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(PolarL10n.string("apple_library.addToPlaylist", defaultValue: "Add to Playlist"))
        } else {
            Menu {
                ForEach(model.playlists, id: \.id) { playlist in
                    Button {
                        addCardsToPlaylist(selectedCards, playlist: playlist)
                    } label: {
                        Label(playlist.name, systemImage: "text.badge.plus")
                    }
                }
                if !model.playlists.isEmpty {
                    Divider()
                }
                Button {
                    pendingBatchPlaylistCards = selectedCards
                    showingNewPlaylist = true
                } label: {
                    Label(
                        PolarL10n.string("apple_library.newPlaylistEllipsis", defaultValue: "New Playlist…"),
                        systemImage: "plus"
                    )
                }
                .disabled(model.playlists.count >= 100)
            } label: {
                Image(systemName: "text.badge.plus")
                    .font(.polar(.body, weight: .semibold))
                    .foregroundStyle(disabled ? PolarColors.inkTertiary : PolarColors.ink)
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .disabled(disabled)
            .accessibilityLabel(
                PolarL10n.string("apple_library.addSelectedToPlaylistA11y", defaultValue: "Add Selected to Playlist")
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

    private func toggleSelection(_ id: String) {
        if selectedIDs.contains(id) {
            selectedIDs.remove(id)
        } else {
            selectedIDs.insert(id)
        }
        feedbackCount += 1
    }

    private func toggleSelectAll() {
        let allIDs = currentSectionSelectableIDs
        let allSelected = !allIDs.isEmpty && selectedIDs.count == allIDs.count
        if allSelected {
            selectedIDs.removeAll()
        } else {
            selectedIDs = Set(allIDs)
        }
        feedbackCount += 1
    }

    private func exitSelectionMode() {
        isSelecting = false
        selectedIDs.removeAll()
        trashHiddenFlownIDs.removeAll()
        trashFadedOtherIDs.removeAll()
        feedbackCount += 1
    }

    private func selectionCheckbox(id: String) -> some View {
        PolarSelectCheckBadge(selected: selectedIDs.contains(id))
    }

    private func launchBatchTrashConfirmation() {
        let orderedIDs = currentSectionSelectableIDs.filter { selectedIDs.contains($0) }
        guard !orderedIDs.isEmpty else { return }

        let allPayloads = buildTrashPayloads(for: orderedIDs)
        let flown = PolarTrashCardPayload.selectFlownCards(from: allPayloads, maxCount: 3)
        let flownIDs = Set(flown.map(\.id))
        let fadedIDs = Set(orderedIDs).subtracting(flownIDs)
        let count = orderedIDs.count
        let targetSection = section
        let idSet = Set(orderedIDs)

        let title: String
        let body: String
        let note: String?
        let actionTitle: String

        switch targetSection {
        case .playlists:
            title = count == 1
                ? PolarL10n.string("apple_library.deletePlaylist", defaultValue: "Delete Playlist")
                : PolarL10n.string("apple_library.deletePlaylists", defaultValue: "Delete Playlists")
            body = PolarL10n.format(
                "apple_library.trashDeletePlaylistsBody",
                defaultValue: "%1$lld selected playlists will be deleted from this profile.",
                Int64(count)
            )
            note = PolarL10n.string(
                "apple_library.deletePlaylistNote",
                defaultValue: "Deleting a playlist doesn't remove its titles from My List or Watched."
            )
            actionTitle = PolarL10n.format(
                "apple_library.deletePlaylistsCountAction",
                defaultValue: "Delete %1$lld Playlists",
                Int64(count)
            )
        case .saved:
            title = PolarL10n.string("apple_library.removeFromMyList", defaultValue: "Remove from My List")
            body = PolarL10n.format(
                "apple_library.trashRemoveSavedBody",
                defaultValue: "%1$lld selected titles will be removed from My List.",
                Int64(count)
            )
            note = PolarL10n.string(
                "apple_library.trashRemoveSavedNote",
                defaultValue: "Removing a title from My List keeps your watch history and playlists intact."
            )
            actionTitle = PolarL10n.format(
                "apple_library.removeTitlesCountAction",
                defaultValue: "Remove %1$lld Titles",
                Int64(count)
            )
        case .watching:
            title = PolarL10n.string("apple_library.removeFromWatchingTitle", defaultValue: "Remove from Watching")
            body = PolarL10n.format(
                "apple_library.trashRemoveWatchingBody",
                defaultValue: "%1$lld selected items will be removed from Continue Watching.",
                Int64(count)
            )
            note = nil
            actionTitle = PolarL10n.format(
                "apple_library.removeItemsCountAction",
                defaultValue: "Remove %1$lld Items",
                Int64(count)
            )
        case .history:
            title = L10n.Detail.markUnwatched
            body = PolarL10n.format(
                "apple_library.trashUnwatchHistoryBody",
                defaultValue: "%1$lld selected items will be cleared from your Watched history.",
                Int64(count)
            )
            note = nil
            actionTitle = PolarL10n.format(
                "apple_library.unwatchItemsCountAction",
                defaultValue: "Unwatch %1$lld Items",
                Int64(count)
            )
        case .downloads:
            title = count == 1
                ? PolarL10n.string("apple_library.deleteDownload", defaultValue: "Delete Download")
                : PolarL10n.string("apple_library.deleteDownloads", defaultValue: "Delete Downloads")
            body = PolarL10n.format(
                "apple_library.trashDeleteDownloadsBody",
                defaultValue: "%1$lld selected offline files will be removed from this device.",
                Int64(count)
            )
            note = nil
            actionTitle = batchDeleteButtonTitle
        case .localFiles:
            title = count == 1
                ? PolarL10n.string("apple_library.removeLocalFileTitle", defaultValue: "Remove Local File")
                : PolarL10n.string("apple_library.removeLocalFilesTitle", defaultValue: "Remove Local Files")
            body = PolarL10n.format(
                "apple_library.trashRemoveLocalFilesBody",
                defaultValue: "%1$lld selected entries will be removed from Polarity's list.",
                Int64(count)
            )
            note = PolarL10n.string(
                "apple_library.localFilesUntouchedNote",
                defaultValue: "Your original files in the Files app stay untouched."
            )
            actionTitle = PolarL10n.format(
                "apple_library.removeFilesCountAction",
                defaultValue: "Remove %1$lld Files",
                Int64(count)
            )
        }

        trashHiddenFlownIDs = flownIDs
        trashFadedOtherIDs = fadedIDs

        trashRequest = PolarTrashConfirmationRequest(
            cards: flown,
            title: title,
            body: body,
            note: note,
            actionTitle: actionTitle,
            onConfirm: {
                performBatchDelete(ids: idSet, for: targetSection)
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

    private func buildTrashPayloads(for orderedIDs: [String]) -> [PolarTrashCardPayload] {
        let frames = trashFrameStore.frames
        switch section {
        case .saved:
            let byID = Dictionary(filteredSaved.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            return orderedIDs.compactMap { id in
                guard let item = byID[id] else { return nil }
                let urls = [item.poster].compactMap { $0 }.filter { !$0.isEmpty }
                return PolarTrashCardPayload(
                    id: id,
                    title: item.name,
                    posterURLs: urls,
                    sourceRect: frames[id] ?? .zero,
                    cornerRadius: PolarRadii.poster,
                    fallbackAspectRatio: 2.0 / 3.0
                )
            }
        case .watching:
            let byID = Dictionary(filteredWatching.map { ($0.videoId, $0) }, uniquingKeysWith: { first, _ in first })
            return orderedIDs.compactMap { id in
                guard let item = byID[id] else { return nil }
                let urls = [item.background, item.poster].compactMap { $0 }.filter { !$0.isEmpty }
                return PolarTrashCardPayload(
                    id: id,
                    title: item.name,
                    posterURLs: urls.isEmpty ? [] : [urls[0]],
                    sourceRect: frames[id] ?? .zero,
                    cornerRadius: displayMode == .list ? PolarRadii.episodeStill : PolarRadii.card,
                    fallbackAspectRatio: 16.0 / 9.0
                )
            }
        case .history:
            let byID = Dictionary(filteredHistory.map { ($0.videoId, $0) }, uniquingKeysWith: { first, _ in first })
            return orderedIDs.compactMap { id in
                guard let item = byID[id] else { return nil }
                let urls = [item.background, item.poster].compactMap { $0 }.filter { !$0.isEmpty }
                return PolarTrashCardPayload(
                    id: id,
                    title: item.name,
                    posterURLs: urls.isEmpty ? [] : [urls[0]],
                    sourceRect: frames[id] ?? .zero,
                    cornerRadius: displayMode == .list ? PolarRadii.episodeStill : PolarRadii.card,
                    fallbackAspectRatio: 16.0 / 9.0
                )
            }
        case .playlists:
            let byID = Dictionary(filteredPlaylists.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            return orderedIDs.compactMap { id in
                guard let playlist = byID[id] else { return nil }
                let entries = hydratedEntries(for: playlist)
                var posterURLs: [String] = []
                for entry in entries {
                    if let poster = entry.poster, !poster.isEmpty, !posterURLs.contains(poster) {
                        posterURLs.append(poster)
                        if posterURLs.count == 4 { break }
                    }
                }
                return PolarTrashCardPayload(
                    id: id,
                    title: playlist.name,
                    posterURLs: posterURLs,
                    sourceRect: frames[id] ?? .zero,
                    cornerRadius: displayMode == .list ? PolarRadii.episodeStill : PolarRadii.card,
                    fallbackAspectRatio: 1.0,
                    placeholderIcon: "film.stack",
                    isPlaylistMosaic: true
                )
            }
        case .downloads:
            let byID = Dictionary(filteredDownloads.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            return orderedIDs.compactMap { id in
                guard let dl = byID[id] else { return nil }
                let urls = [dl.background, dl.poster].compactMap { $0 }.filter { !$0.isEmpty }
                return PolarTrashCardPayload(
                    id: id,
                    title: dl.name,
                    posterURLs: urls.isEmpty ? [] : [urls[0]],
                    sourceRect: frames[id] ?? .zero,
                    cornerRadius: PolarRadii.episodeStill,
                    fallbackAspectRatio: 16.0 / 9.0,
                    placeholderIcon: "arrow.down.circle"
                )
            }
        case .localFiles:
            let byID = Dictionary(filteredLocalFiles.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            return orderedIDs.compactMap { id in
                guard let file = byID[id] else { return nil }
                return PolarTrashCardPayload(
                    id: id,
                    title: file.name,
                    posterURLs: [],
                    sourceRect: frames[id] ?? .zero,
                    cornerRadius: PolarRadii.episodeStill,
                    fallbackAspectRatio: 16.0 / 9.0,
                    placeholderIcon: "film"
                )
            }
        }
    }

    private var batchDeleteShortLabel: String {
        switch section {
        case .saved, .watching, .localFiles: L10n.Common.remove
        case .history: PolarL10n.string("apple_library.unwatchAction", defaultValue: "Unwatch")
        case .playlists, .downloads: L10n.Common.delete
        }
    }

    private var batchDeleteButtonTitle: String {
        let n = selectedIDs.count
        switch section {
        case .saved, .watching, .localFiles:
            return PolarL10n.format("apple_library.removeCount", defaultValue: "Remove %1$lld", Int64(n))
        case .history:
            return PolarL10n.format("apple_library.markCountUnwatched", defaultValue: "Mark %1$lld Unwatched", Int64(n))
        case .playlists:
            return PolarL10n.format("apple_library.deleteCount", defaultValue: "Delete %1$lld", Int64(n))
        case .downloads:
            let bytes = filteredDownloads
                .filter { selectedIDs.contains($0.id) }
                .reduce(Int64(0)) { $0 + Int64($1.total ?? $1.received) }
            if bytes > 0 {
                return PolarL10n.format(
                    "apple_library.deleteCountFreeSize",
                    defaultValue: "Delete %1$lld · Free %2$@",
                    Int64(n),
                    LibraryDateFormatting.byteCount(bytes)
                )
            }
            return PolarL10n.format("apple_library.deleteCount", defaultValue: "Delete %1$lld", Int64(n))
        }
    }

    private func performBatchDelete(ids explicitIDs: Set<String>? = nil, for explicitSection: LibrarySection? = nil) {
        let ids = explicitIDs ?? selectedIDs
        let targetSection = explicitSection ?? section
        switch targetSection {
        case .saved:
            let targets = model.library.filter { ids.contains($0.id) }.map(\.asCard)
            for card in targets {
                model.toggleLibrary(card: card)
            }
            if !targets.isEmpty {
                polarToast?.showUndo(
                    targets.count == 1
                        ? PolarL10n.string("apple_library.toastRemovedFromMyList", defaultValue: "Removed from My List")
                        : PolarL10n.format(
                            "apple_library.toastRemovedCountFromMyList",
                            defaultValue: "Removed %1$lld from My List",
                            Int64(targets.count)
                        ),
                    onUndo: {
                        for card in targets {
                            if !model.isSaved(card.id) {
                                model.toggleLibrary(card: card)
                            }
                        }
                    }
                )
            }
        case .watching:
            let targets = model.continueWatching.filter { ids.contains($0.videoId) }
            var snapshots: [Resume] = []
            for item in targets {
                snapshots.append(contentsOf: model.removeFromContinueWatching(videoId: item.videoId, metaId: item.metaId))
            }
            if !snapshots.isEmpty {
                polarToast?.showUndo(
                    targets.count == 1
                        ? PolarL10n.string(
                            "apple_library.toastRemovedFromContinueWatching",
                            defaultValue: "Removed from Continue Watching"
                        )
                        : PolarL10n.format(
                            "apple_library.toastRemovedCountFromContinueWatching",
                            defaultValue: "Removed %1$lld from Continue Watching",
                            Int64(targets.count)
                        ),
                    onUndo: {
                        model.restoreResumes(snapshots)
                    }
                )
            }
        case .history:
            let snap = model.markEpisodesUnwatched(Array(ids))
            if !snap.isEmpty {
                polarToast?.showUndo(
                    ids.count == 1
                        ? PolarL10n.string("apple_library.toastMarkedUnwatched", defaultValue: "Marked as Unwatched")
                        : PolarL10n.format(
                            "apple_library.toastMarkedCountUnwatched",
                            defaultValue: "Marked %1$lld as Unwatched",
                            Int64(ids.count)
                        ),
                    onUndo: {
                        model.restoreResumes(snap)
                    }
                )
            }
        case .playlists:
            var deleted = 0
            for id in ids {
                do {
                    try model.deletePlaylist(id: id)
                    deleted += 1
                } catch {
                    playlistError = CoreDiagnostics.redact(error.localizedDescription)
                }
            }
            if deleted > 0 {
                polarToast?.show(
                    PolarL10n.format(
                        "apple_library.toastDeletedPlaylistsCount",
                        defaultValue: "Deleted %1$lld playlists",
                        Int64(deleted)
                    ),
                    tone: .info
                )
            }
        case .downloads:
            for id in ids {
                model.deleteDownload(id: id)
            }
            if !ids.isEmpty {
                polarToast?.show(
                    PolarL10n.format(
                        "apple_library.toastDeletedDownloadsCount",
                        defaultValue: "Deleted %1$lld downloads",
                        Int64(ids.count)
                    ),
                    tone: .info
                )
            }
        case .localFiles:
            for id in ids {
                model.localFiles.remove(id: id)
                LocalVideoPreviewCache.shared.remove(for: id)
            }
            if !ids.isEmpty {
                polarToast?.show(
                    PolarL10n.format(
                        "apple_library.toastRemovedLocalFilesCount",
                        defaultValue: "Removed %1$lld local files",
                        Int64(ids.count)
                    ),
                    tone: .info
                )
            }
        }
        selectedIDs.removeAll()
        isSelecting = false
        feedbackCount += 1
    }

    // MARK: - Single-Item & Batch Action Helpers with Undo Toasts

    private func isMovieMarkedWatched(_ metaId: String) -> Bool {
        model.watchHistory.contains { entry in
            entry.metaId == metaId
                && ((entry.duration > 0 && entry.progressFraction >= watchedThreshold)
                    || (entry.duration > 0 && entry.position >= entry.duration))
        }
    }

    private func toggleMovieWatchedWithUndo(card: Card, currentlyWatched: Bool) {
        if currentlyWatched {
            let snap = model.markEpisodesUnwatched([card.id])
            feedbackCount += 1
            polarToast?.showUndo(
                PolarL10n.string("apple_library.toastMarkedUnwatched", defaultValue: "Marked as Unwatched"),
                onUndo: {
                    model.restoreResumes(snap)
                }
            )
        } else {
            let snap = model.markEpisodesWatched([
                (videoId: card.id, metaId: card.id, kind: card.kind, duration: 1),
            ])
            feedbackCount += 1
            polarToast?.showUndo(
                PolarL10n.string("apple_library.toastMarkedWatched", defaultValue: "Marked as Watched"),
                onUndo: {
                    model.restoreResumes(snap)
                }
            )
        }
    }

    private func removeFromMyListWithUndo(_ card: Card) {
        model.toggleLibrary(card: card)
        feedbackCount += 1
        polarToast?.showUndo(
            PolarL10n.string("apple_library.toastRemovedFromMyList", defaultValue: "Removed from My List"),
            onUndo: {
                if !model.isSaved(card.id) {
                    model.toggleLibrary(card: card)
                }
            }
        )
    }

    private func removeFromContinueWatchingWithUndo(_ item: Resume) {
        let snap = model.removeFromContinueWatching(videoId: item.videoId, metaId: item.metaId)
        feedbackCount += 1
        let restoreList = snap.isEmpty ? [item] : snap
        polarToast?.showUndo(
            PolarL10n.string(
                "apple_library.toastRemovedFromContinueWatching",
                defaultValue: "Removed from Continue Watching"
            ),
            onUndo: {
                model.restoreResumes(restoreList)
            }
        )
    }

    private func markResumeWatchedWithUndo(_ item: Resume) {
        let prior = [item]
        let completed = Resume(
            metaId: item.metaId,
            videoId: item.videoId,
            kind: item.kind,
            name: item.name,
            poster: item.poster,
            background: item.background,
            season: item.season,
            episode: item.episode,
            episodeTitle: item.episodeTitle,
            position: max(item.duration, 1),
            duration: max(item.duration, 1),
            streamJson: item.streamJson,
            updatedAt: UInt64(max(0, Date().timeIntervalSince1970 * 1000))
        )
        model.markWatched(resume: completed)
        feedbackCount += 1
        polarToast?.showUndo(
            PolarL10n.string("apple_library.toastMarkedWatched", defaultValue: "Marked as Watched"),
            onUndo: {
                model.restoreResumes(prior)
            }
        )
    }

    private func markResumeUnwatchedWithUndo(_ item: Resume) {
        let snap = model.markEpisodesUnwatched([item.videoId])
        feedbackCount += 1
        let restoreList = snap.isEmpty ? [item] : snap
        polarToast?.showUndo(
            PolarL10n.string("apple_library.toastMarkedUnwatched", defaultValue: "Marked as Unwatched"),
            onUndo: {
                model.restoreResumes(restoreList)
            }
        )
    }

    private func markBatchMoviesWatched(_ movies: [SavedTitle]) {
        let payload = movies.map { (videoId: $0.id, metaId: $0.id, kind: $0.kind, duration: 1.0) }
        let snap = model.markEpisodesWatched(payload)
        exitSelectionMode()
        polarToast?.showUndo(
            movies.count == 1
                ? PolarL10n.string("apple_library.toastMarkedWatched", defaultValue: "Marked as Watched")
                : PolarL10n.format(
                    "apple_library.toastMarkedMoviesWatched",
                    defaultValue: "Marked %1$lld Movies Watched",
                    Int64(movies.count)
                ),
            onUndo: {
                model.restoreResumes(snap)
            }
        )
    }

    private func markBatchWatchingWatched() {
        let targets = filteredWatching.filter { selectedIDs.contains($0.videoId) }
        guard !targets.isEmpty else { return }
        let payload = targets.map { (videoId: $0.videoId, metaId: $0.metaId, kind: $0.kind, duration: max($0.duration, 1)) }
        let snap = model.markEpisodesWatched(payload)
        exitSelectionMode()
        polarToast?.showUndo(
            targets.count == 1
                ? PolarL10n.string("apple_library.toastMarkedWatched", defaultValue: "Marked as Watched")
                : PolarL10n.format(
                    "apple_library.toastMarkedCountWatched",
                    defaultValue: "Marked %1$lld as Watched",
                    Int64(targets.count)
                ),
            onUndo: {
                model.restoreResumes(snap)
            }
        )
    }

    private func addCardsToPlaylist(_ cards: [Card], playlist: PlaylistRecord) {
        let existingIDs = Set(playlist.items.map(\.id))
        var added = 0
        for card in cards where !existingIDs.contains(card.id) {
            do {
                try model.togglePlaylistMembership(playlistId: playlist.id, card: card)
                added += 1
            } catch {
                playlistError = CoreDiagnostics.redact(error.localizedDescription)
            }
        }
        exitSelectionMode()
        if added > 0 {
            polarToast?.show(
                PolarL10n.format(
                    "apple_library.toastAddedTitlesToPlaylist",
                    defaultValue: "Added %1$lld titles to \"%2$@\"",
                    Int64(added),
                    playlist.name
                ),
                tone: .success
            )
        } else {
            polarToast?.show(
                PolarL10n.format(
                    "apple_library.toastAlreadyInPlaylist",
                    defaultValue: "Already in \"%1$@\"",
                    playlist.name
                ),
                tone: .info
            )
        }
    }

    private func createPlaylistFromPrompt() {
        let trimmed = String(newPlaylistName.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
        let batchCards = pendingBatchPlaylistCards
        newPlaylistName = ""
        pendingBatchPlaylistCards = []
        guard !trimmed.isEmpty else { return }
        do {
            let created = try model.createPlaylist(name: trimmed, firstCard: batchCards.first)
            if batchCards.count > 1 {
                for card in batchCards.dropFirst() {
                    try model.togglePlaylistMembership(playlistId: created.id, card: card)
                }
                exitSelectionMode()
            }
            playlistError = nil
            feedbackCount += 1
            polarToast?.show(
                PolarL10n.format("apple_library.toastCreatedNamed", defaultValue: "Created \"%1$@\"", created.name),
                tone: .success
            )
        } catch {
            playlistError = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func shareSummaryText(for card: Card) -> String {
        if let year = card.releaseInfo, !year.isEmpty {
            return "\(card.name) (\(year))"
        }
        return card.name
    }

    // MARK: - Async Loaders

    private func resolveViewingLimits() async {
        let limit = viewingLimit
        guard limit.isRestricted else {
            blockedTitleIDs = []
            resolvedViewingLimitKey = limit.cacheKey
            return
        }
        var seen = Set<String>()
        var cards: [Card] = []
        func collect(_ card: Card) {
            if seen.insert(card.id).inserted {
                cards.append(card)
            }
        }
        for item in model.library { collect(item.asCard) }
        for item in model.continueWatching { collect(item.asCard) }
        for item in model.watchHistory { collect(item.asCard) }
        for item in model.downloads { collect(item.asCard) }
        for list in model.playlists {
            for entry in list.items {
                collect(model.resolvedPlaylistDisplay(for: entry).asCard)
            }
        }

        guard !cards.isEmpty else {
            blockedTitleIDs = []
            resolvedViewingLimitKey = limit.cacheKey
            return
        }

        let allowed = await ViewingLimitCertificationResolver.shared.filterCards(
            cards,
            limit: limit,
            client: model.client
        )
        guard !Task.isCancelled else { return }
        let allowedIDs = Set(allowed.map(\.id))
        blockedTitleIDs = seen.subtracting(allowedIDs)
        resolvedViewingLimitKey = limit.cacheKey
    }

    private func refreshFreeDeviceBytes() async {
        let bytes: Int64? = await Task.detached(priority: .utility) {
            let url = URL(fileURLWithPath: NSHomeDirectory())
            let values = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
            return values?.volumeAvailableCapacityForImportantUsage
        }.value
        guard !Task.isCancelled else { return }
        freeDeviceBytes = bytes
    }

    // MARK: - Shared Subviews

    private func clearCurrentFilters() {
        searchQuery = ""
        kindFilter = .all
        downloadFilter = .all
        focusedDownloadMetaID = nil
        feedbackCount += 1
    }

    private var noMatchesView: some View {
        PolarEmptyState(
            art: .cards,
            title: PolarL10n.string("apple_library.noMatchingItemsTitle", defaultValue: "No Matching Items"),
            message: PolarL10n.format(
                "apple_library.noMatchingItemsMessage",
                defaultValue: "Nothing in %1$@ matches your current search or filter.",
                section.title
            ),
            compact: true,
            actionTitle: PolarL10n.string("apple_library.clearFilters", defaultValue: "Clear Filters")
        ) {
            clearCurrentFilters()
        }
        .padding(.top, 20)
    }

    private func viewingLimitFilteredEmptyState(hiddenCount: Int) -> some View {
        centeredListContainer {
            PolarNoticeCard(
                icon: "lock.shield",
                title: ViewingLimit.notice,
                message: PolarL10n.format(
                    "apple_library.viewingLimitHiddenMessage",
                    defaultValue: "%1$lld titles are hidden by this profile's viewing limit.",
                    Int64(hiddenCount)
                )
            )
        }
        .padding(.horizontal, horizontalGutter)
        .padding(.top, 20)
    }

    private func viewingLimitFootnote(hiddenCount: Int) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "lock.shield")
                .font(.polar(.caption))
            Text(
                PolarL10n.format(
                    "apple_library.viewingLimitHiddenFootnote",
                    defaultValue: "%1$lld titles hidden — %2$@",
                    Int64(hiddenCount),
                    ViewingLimit.notice
                )
            )
            .font(.polar(.caption).monospacedDigit())
        }
        .foregroundStyle(PolarColors.inkTertiary)
        .padding(.top, 4)
    }

    private func inlineErrorBanner(_ message: String, onDismiss: @escaping () -> Void) -> some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(PolarColors.danger)
            Text(CoreDiagnostics.redact(message))
                .font(.polar(.caption))
                .foregroundStyle(PolarColors.danger)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 4)
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.polar(.caption, weight: .bold))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(PolarL10n.string("apple_library.dismissErrorA11y", defaultValue: "Dismiss Error"))
        }
        .padding(.leading, 12)
        .padding(.trailing, 4)
        .padding(.vertical, 4)
        .background(PolarColors.danger.opacity(0.12), in: RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
                .strokeBorder(PolarColors.danger.opacity(0.24), lineWidth: 0.75)
        )
    }
}

// MARK: - Watch Stats Model & Sheet

private struct LibraryWatchStats: Equatable {
    static let empty = LibraryWatchStats(
        watchedTitlesCount: 0,
        moviesWatchedCount: 0,
        showsWatchedCount: 0,
        episodesWatchedCount: 0,
        totalWatchedSeconds: 0,
        inProgressCount: 0,
        savedCount: 0,
        savedCompletedCount: 0,
        offlineCount: 0,
        offlineBytes: 0
    )

    let watchedTitlesCount: Int
    let moviesWatchedCount: Int
    let showsWatchedCount: Int
    let episodesWatchedCount: Int
    let totalWatchedSeconds: Double
    let inProgressCount: Int
    let savedCount: Int
    let savedCompletedCount: Int
    let offlineCount: Int
    let offlineBytes: Int64

    var hasActivity: Bool {
        watchedTitlesCount > 0 || episodesWatchedCount > 0 || inProgressCount > 0 || totalWatchedSeconds >= 60
    }

    var savedCompletionPercent: Int {
        guard savedCount > 0 else { return 0 }
        return Int((Double(savedCompletedCount) / Double(savedCount) * 100).rounded())
    }

    static func compute(
        history: [Resume],
        watching: [Resume],
        library: [SavedTitle],
        downloadProgress: [Resume],
        downloads: [OfflineDownload]
    ) -> LibraryWatchStats {
        let maxEntrySeconds: Double = 24 * 3600
        let threshold = PolarWatched.threshold

        var byVideo: [String: Resume] = [:]
        for entry in history + watching + downloadProgress {
            if let existing = byVideo[entry.videoId] {
                if entry.position > existing.position || entry.updatedAt > existing.updatedAt {
                    byVideo[entry.videoId] = entry
                }
            } else {
                byVideo[entry.videoId] = entry
            }
        }

        var watchedMovieIDs = Set<String>()
        var watchedShowIDs = Set<String>()
        var episodesWatched = 0
        var totalSeconds: Double = 0

        for entry in byVideo.values {
            let isWatched = (entry.duration > 0 && entry.progressFraction >= threshold)
                || (entry.duration > 0 && entry.position >= entry.duration)
            let isSeriesEntry = entry.kind == "series" || entry.season != nil

            if isWatched {
                if isSeriesEntry {
                    watchedShowIDs.insert(entry.metaId)
                    episodesWatched += 1
                } else {
                    watchedMovieIDs.insert(entry.metaId)
                }
                // Exclude manual-watched 1s sentinels from duration totals.
                if entry.duration > 1.0 {
                    totalSeconds += min(entry.duration, maxEntrySeconds)
                }
            } else if entry.position >= 60 {
                totalSeconds += min(entry.position, maxEntrySeconds)
            }
        }

        let completedMetaIDs = watchedMovieIDs.union(watchedShowIDs)
        let savedCompleted = library.filter { completedMetaIDs.contains($0.id) }.count
        let completedDownloads = downloads.filter { $0.state == .done }
        let offlineBytes = completedDownloads.reduce(Int64(0)) { $0 + Int64($1.total ?? $1.received) }

        return LibraryWatchStats(
            watchedTitlesCount: watchedMovieIDs.count + watchedShowIDs.count,
            moviesWatchedCount: watchedMovieIDs.count,
            showsWatchedCount: watchedShowIDs.count,
            episodesWatchedCount: episodesWatched,
            totalWatchedSeconds: totalSeconds,
            inProgressCount: watching.count,
            savedCount: library.count,
            savedCompletedCount: savedCompleted,
            offlineCount: completedDownloads.count,
            offlineBytes: offlineBytes
        )
    }

    @MainActor
    static func formatDuration(_ seconds: Double) -> String {
        guard seconds >= 60 else { return "—" }
        return PolarL10n.shared.formatDuration(seconds)
    }
}

private struct WatchStatsSheetView: View {
    let stats: LibraryWatchStats
    let profileName: String?
    let onOpenSection: (LibraryView.LibrarySection) -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.polarAccent) private var accent

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: PolarSpacing.md) {
                    LazyVGrid(
                        columns: [GridItem(.adaptive(minimum: 155), spacing: 12)],
                        spacing: 12
                    ) {
                        insightTile(
                            title: PolarL10n.string("apple_library.statsTotalWatchTime", defaultValue: "Total Watch Time"),
                            value: LibraryWatchStats.formatDuration(stats.totalWatchedSeconds),
                            detail: stats.inProgressCount > 0
                                ? PolarL10n.format(
                                    "apple_library.statsInProgressCount",
                                    defaultValue: "%1$lld in progress",
                                    Int64(stats.inProgressCount)
                                )
                                : PolarL10n.string("apple_library.statsTrackedPlayback", defaultValue: "Tracked playback")
                        )
                        insightTile(
                            title: PolarL10n.string("apple_library.statsWatchedTitles", defaultValue: "Watched Titles"),
                            value: PolarL10n.shared.formatNumber(stats.watchedTitlesCount),
                            detail: PolarL10n.format(
                                "apple_library.playlistSummaryMoviesAndShows",
                                defaultValue: "%1$@ · %2$@",
                                PolarL10n.format(
                                    "apple_library.moviesCountLower",
                                    defaultValue: "%1$lld movies",
                                    Int64(stats.moviesWatchedCount)
                                ),
                                PolarL10n.format(
                                    "apple_library.showsCountLower",
                                    defaultValue: "%1$lld shows",
                                    Int64(stats.showsWatchedCount)
                                )
                            )
                        )
                        insightTile(
                            title: PolarL10n.string("apple_library.statsEpisodesWatched", defaultValue: "Episodes Watched"),
                            value: PolarL10n.shared.formatNumber(stats.episodesWatchedCount),
                            detail: PolarL10n.format(
                                "apple_library.statsAcrossShows",
                                defaultValue: "Across %1$lld shows",
                                Int64(stats.showsWatchedCount)
                            )
                        )
                        insightTile(
                            title: PolarL10n.string("apple_library.statsOfflineStorage", defaultValue: "Offline Storage"),
                            value: LibraryDateFormatting.byteCount(stats.offlineCount > 0 ? stats.offlineBytes : 0),
                            detail: PolarL10n.format(
                                "apple_library.statsItemsReadyOffline",
                                defaultValue: "%1$lld items ready offline",
                                Int64(stats.offlineCount)
                            )
                        )
                    }

                    if stats.savedCount > 0 {
                        VStack(alignment: .leading, spacing: 8) {
                            HStack {
                                Text(PolarL10n.string("apple_library.statsMyListProgress", defaultValue: "My List Progress"))
                                    .polarText(.headline)
                                    .foregroundStyle(PolarColors.ink)
                                Spacer()
                                Text(
                                    PolarL10n.format(
                                        "apple_library.statsProgressSummary",
                                        defaultValue: "%1$lld of %2$lld (%3$lld%%)",
                                        Int64(stats.savedCompletedCount),
                                        Int64(stats.savedCount),
                                        Int64(stats.savedCompletionPercent)
                                    )
                                )
                                .font(.polar(.caption, weight: .semibold).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                            }
                            ProgressView(value: Double(stats.savedCompletedCount), total: Double(max(stats.savedCount, 1)))
                                .tint(accent)
                        }
                        .padding(14)
                        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                        )
                    }

                    VStack(spacing: 8) {
                        quickJumpRow(
                            title: PolarL10n.string("apple_library.statsViewWatchedHistory", defaultValue: "View Watched History"),
                            icon: "checkmark.circle",
                            target: .history
                        )
                        if stats.offlineCount > 0 {
                            quickJumpRow(
                                title: PolarL10n.string(
                                    "apple_library.statsManageOfflineDownloads",
                                    defaultValue: "Manage Offline Downloads"
                                ),
                                icon: "arrow.down.circle",
                                target: .downloads
                            )
                        }
                    }
                }
                .padding(PolarSpacing.md)
            }
            .polarImmediateScrollTouches()
            .background(PolarColors.sheet.ignoresSafeArea())
            .navigationTitle(
                profileName.map {
                    PolarL10n.format("apple_library.profileStatsTitle", defaultValue: "%1$@'s Stats", $0)
                } ?? PolarL10n.string("apple_library.watchInsights", defaultValue: "Watch Insights")
            )
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button(L10n.Common.done) {
                        dismiss()
                    }
                    .foregroundStyle(PolarColors.ink)
                }
            }
        }
    }

    private func insightTile(title: String, value: String, detail: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .polarText(.caption)
                .foregroundStyle(PolarColors.inkSecondary)
            Text(value)
                .font(.polar(22, weight: .bold, relativeTo: .title3).monospacedDigit())
                .foregroundStyle(PolarColors.ink)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
            Text(detail)
                .font(.polar(.caption2).monospacedDigit())
                .foregroundStyle(PolarColors.inkTertiary)
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(14)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
    }

    private func quickJumpRow(title: String, icon: String, target: LibraryView.LibrarySection) -> some View {
        Button {
            onOpenSection(target)
        } label: {
            HStack(spacing: 12) {
                PolarMonochromeIconTile(icon)
                Text(title)
                    .polarText(.headline)
                    .foregroundStyle(PolarColors.ink)
                Spacer()
                Image(systemName: "chevron.forward")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            .padding(.horizontal, 14)
            .frame(minHeight: 52)
            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

// MARK: - Local Video Thumbnail & Metadata Cache + Row

private struct LocalVideoPreview: @unchecked Sendable {
    let thumbnail: UIImage?
    let durationText: String?
    let resolutionText: String?
}

@MainActor
private final class LocalVideoPreviewCache {
    static let shared = LocalVideoPreviewCache()

    private var entries: [String: LocalVideoPreview] = [:]
    private var order: [String] = []
    private let maxEntries = 80

    private init() {}

    func preview(for id: String) -> LocalVideoPreview? {
        entries[id]
    }

    func store(_ preview: LocalVideoPreview, for id: String) {
        if entries[id] == nil {
            order.append(id)
        }
        entries[id] = preview
        while order.count > maxEntries {
            let evicted = order.removeFirst()
            entries.removeValue(forKey: evicted)
        }
    }

    func remove(for id: String) {
        entries.removeValue(forKey: id)
        order.removeAll { $0 == id }
    }

    func clearAll() {
        entries.removeAll()
        order.removeAll()
    }

    nonisolated static func extractPreview(from url: URL) async -> LocalVideoPreview {
        await Task.detached(priority: .utility) {
            let asset = AVURLAsset(url: url)
            var durationSeconds: Double?
            if let cmDuration = try? await asset.load(.duration) {
                let sec = CMTimeGetSeconds(cmDuration)
                if sec.isFinite && sec > 0 {
                    durationSeconds = sec
                }
            }

            var resolutionText: String?
            if let track = try? await asset.loadTracks(withMediaType: .video).first,
               let naturalSize = try? await track.load(.naturalSize),
               let transform = try? await track.load(.preferredTransform) {
                let transformed = naturalSize.applying(transform)
                let width = Int(abs(transformed.width).rounded())
                let height = Int(abs(transformed.height).rounded())
                let longSide = max(width, height)
                let shortSide = min(width, height)
                if longSide > 0 && shortSide > 0 {
                    if longSide >= 3800 || shortSide >= 2100 {
                        resolutionText = "4K"
                    } else if shortSide >= 1400 {
                        resolutionText = "1440p"
                    } else if shortSide >= 1000 {
                        resolutionText = "1080p"
                    } else if shortSide >= 700 {
                        resolutionText = "720p"
                    } else if shortSide >= 450 {
                        resolutionText = "480p"
                    } else {
                        resolutionText = "\(width)×\(height)"
                    }
                }
            }

            var thumbnail: UIImage?
            let generator = AVAssetImageGenerator(asset: asset)
            generator.appliesPreferredTrackTransform = true
            generator.maximumSize = CGSize(width: 240, height: 150)
            let seekSeconds: Double = if let dur = durationSeconds, dur > 10 {
                min(15.0, dur * 0.12)
            } else {
                0.5
            }
            let targetTime = CMTime(seconds: seekSeconds, preferredTimescale: 600)
            if let result = try? await generator.image(at: targetTime) {
                thumbnail = UIImage(cgImage: result.image)
            }

            return LocalVideoPreview(
                thumbnail: thumbnail,
                durationText: durationSeconds.map(Self.formatDuration),
                resolutionText: resolutionText
            )
        }.value
    }

    private nonisolated static func formatDuration(_ seconds: Double) -> String {
        let total = max(0, Int(seconds.rounded()))
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 {
            return String(format: "%d:%02d:%02d", h, m, s)
        }
        return String(format: "%d:%02d", m, s)
    }
}

private enum LibraryDateFormatting {
    @MainActor
    static func relativeString(for date: Date) -> String {
        let delta = Date().timeIntervalSince(date)
        if delta >= 0 && delta < 60 {
            return PolarL10n.string("apple_library.justNow", defaultValue: "Just now")
        }
        return PolarL10n.shared.formatRelativeDate(date)
    }

    @MainActor
    static func byteCount(_ bytes: Int64) -> String {
        bytes.formatted(.byteCount(style: .file).locale(PolarL10n.shared.locale))
    }

    @MainActor
    static func percent(_ fraction: Double) -> String {
        let clamped = max(0, min(1, fraction))
        return clamped.formatted(.percent.precision(.fractionLength(0)).locale(PolarL10n.shared.locale))
    }
}

private struct LocalFileRowView: View {
    let file: LocalMediaFile
    @Bindable var model: AppModel
    let isSelecting: Bool
    let isSelected: Bool
    let accent: Color
    let trashHiddenFlownIDs: Set<String>
    let trashFadedOtherIDs: Set<String>
    let onPlay: (Bool) -> Void
    let onToggleSelect: () -> Void
    let onRename: () -> Void
    let onRemove: () -> Void

    @Environment(\.motionReduced) private var reduceMotion
    @State private var preview: LocalVideoPreview?

    private var fileExtension: String {
        URL(fileURLWithPath: file.fallbackPath).pathExtension.uppercased()
    }

    private var metadataLine: String {
        var parts: [String] = []
        if let res = preview?.resolutionText {
            parts.append(res)
        } else if !fileExtension.isEmpty {
            parts.append(fileExtension)
        }
        if let size = file.fileSize {
            parts.append(LibraryDateFormatting.byteCount(size))
        }
        parts.append(LibraryDateFormatting.relativeString(for: file.addedAt))
        return parts.joined(separator: " · ")
    }

    var body: some View {
        HStack(spacing: 12) {
            if isSelecting {
                PolarSelectCheckBadge(selected: isSelected)
            }

            Button {
                if isSelecting {
                    onToggleSelect()
                } else {
                    onPlay(true)
                }
            } label: {
                HStack(spacing: 12) {
                    ZStack(alignment: .bottomTrailing) {
                        RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
                            .fill(PolarColors.surfaceElevated)
                            .frame(width: 84, height: 52)
                            .overlay {
                                if let thumb = preview?.thumbnail {
                                    Image(uiImage: thumb)
                                        .resizable()
                                        .scaledToFill()
                                } else if !fileExtension.isEmpty {
                                    Text(fileExtension)
                                        .font(.polar(.caption2, weight: .bold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                } else {
                                    Image(systemName: "film")
                                        .font(.polar(.title3))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                            }
                            .clipShape(RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
                                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                            )
                            .polarTrashSource(id: file.id, active: isSelecting)

                        if let duration = preview?.durationText {
                            Text(duration)
                                .font(.polar(10, weight: .semibold, relativeTo: .caption2).monospacedDigit())
                                .foregroundStyle(PolarColors.onArtworkInk)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 2)
                                .background(PolarColors.onArtworkScrim, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
                                .padding(4)
                        }
                    }
                    .scaleEffect(isSelecting && isSelected && !reduceMotion ? 0.94 : 1.0)
                    .animation(
                        reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.24),
                        value: isSelected
                    )
                    .polarTrashItemVisibility(
                        id: file.id,
                        flownIDs: trashHiddenFlownIDs,
                        fadedIDs: trashFadedOtherIDs
                    )

                    VStack(alignment: .leading, spacing: 3) {
                        Text(file.name)
                            .polarText(.headline)
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        Text(metadataLine)
                            .font(.polar(.caption).monospacedDigit())
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 4)
                    if !isSelecting {
                        Image(systemName: "play.circle.fill")
                            .font(.polar(.title2))
                            .foregroundStyle(PolarColors.ink)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(isSelecting && isSelected ? .isSelected : [])

            if !isSelecting {
                Button(action: onRemove) {
                    Image(systemName: "trash")
                        .font(.polar(.body))
                        .foregroundStyle(PolarColors.inkTertiary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(
                    PolarL10n.format("apple_library.removeTarget", defaultValue: "Remove %1$@", file.name)
                )
            }
        }
        .padding(12)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                .strokeBorder(isSelecting && isSelected ? accent : PolarColors.hairline, lineWidth: isSelecting && isSelected ? 1.5 : 0.5)
        )
        .contextMenu {
            Button {
                onPlay(true)
            } label: {
                Label(L10n.Detail.play, systemImage: "play.fill")
            }
            Button {
                onPlay(false)
            } label: {
                Label(L10n.Detail.restart, systemImage: "arrow.counterclockwise")
            }
            Button(action: onRename) {
                Label(PolarL10n.string("apple_library.rename", defaultValue: "Rename"), systemImage: "pencil")
            }
            Divider()
            Button(role: .destructive, action: onRemove) {
                Label(
                    PolarL10n.string("apple_library.removeFromList", defaultValue: "Remove from List"),
                    systemImage: "trash"
                )
            }
        }
        .task(id: file.id) {
            if let cached = LocalVideoPreviewCache.shared.preview(for: file.id) {
                preview = cached
                return
            }
            guard let resolved = model.localFiles.resolvePlayableURL(for: file) else { return }
            let stop = resolved.stopAccess
            defer { stop() }
            let loaded = await LocalVideoPreviewCache.extractPreview(from: resolved.url)
            guard !Task.isCancelled else { return }
            LocalVideoPreviewCache.shared.store(loaded, for: file.id)
            preview = loaded
        }
    }
}

// MARK: - Network Reachability Monitor (Airplane Mode / Offline Guidance)

private final class PathMonitorBox: @unchecked Sendable {
    private let lock = NSLock()
    private var monitor: NWPathMonitor?

    func start(queue: DispatchQueue, onChange: @escaping @Sendable (Bool) -> Void) {
        lock.lock()
        guard monitor == nil else {
            lock.unlock()
            return
        }
        let next = NWPathMonitor()
        next.pathUpdateHandler = { path in
            onChange(path.status != .satisfied)
        }
        monitor = next
        lock.unlock()
        next.start(queue: queue)
    }

    func stop() {
        lock.lock()
        let current = monitor
        monitor = nil
        lock.unlock()
        current?.pathUpdateHandler = nil
        current?.cancel()
    }

    deinit {
        stop()
    }
}

@Observable
@MainActor
private final class LibraryNetworkMonitor {
    private(set) var isOffline = false
    private let box = PathMonitorBox()
    private let queue = DispatchQueue(label: "polarity.library.reachability", qos: .utility)

    func start() {
        box.start(queue: queue) { [weak self] offline in
            Task { @MainActor [weak self] in
                if self?.isOffline != offline {
                    self?.isOffline = offline
                }
            }
        }
    }

    func stop() {
        box.stop()
    }
}

// MARK: - Watching / Watched Card

private enum LibraryLogoCache {
    @MainActor static var urls: [String: String] = [:]
}

/// Unified r12 widescreen card for Library → Watching & Watched, with cached title logo lookup,
/// matched-frame drawer opening, trailing overflow menu, and selection overlay.
private struct LibraryWatchingCard<MenuContent: View>: View {
    let item: Resume
    @Bindable var model: AppModel
    var isWatchingSection: Bool = true
    var isSelecting: Bool = false
    var isSelected: Bool = false
    var onToggleSelect: (() -> Void)? = nil
    @ViewBuilder let menuContent: () -> MenuContent

    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarAccent) private var accent
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarWatchedThreshold) private var watchedThreshold
    @State private var box = ScreenFrameBox()
    @State private var resolvedLogoURL: String?

    private var effectiveLogoURL: String? {
        resolvedLogoURL ?? LibraryLogoCache.urls[item.metaId]
    }

    private var metadata: String {
        if !isWatchingSection {
            let isCompleted = (item.duration > 0 && item.progressFraction >= watchedThreshold)
                || item.duration <= 0
                || item.position >= item.duration
            if isCompleted {
                if let season = item.season, let episode = item.episode {
                    return PolarL10n.format(
                        "apple_library.seasonEpisodeWatched",
                        defaultValue: "%1$@ · Watched",
                        L10n.Media.seasonEpisode(season: Int(season), episode: Int(episode))
                    )
                }
                return PolarL10n.string("apple_library.watched", defaultValue: "Watched")
            }
        }
        let formatted = AppleTVContinueWatchingCard<EmptyView>.formatMetadata(
            season: item.season,
            episode: item.episode,
            position: item.position,
            duration: item.duration
        )
        return formatted.isEmpty && !isWatchingSection
            ? PolarL10n.string("apple_library.watched", defaultValue: "Watched")
            : formatted
    }

    private func openDrawer() {
        PolarHaptics.impact(.light, intensity: 0.65)
        let frame = box.artFrame.width > 1 ? box.artFrame : box.frame
        let origin = frame.width > 1 && frame.height > 1
            ? TitleDrawerOrigin(
                frame: frame,
                imageURL: item.background ?? item.poster,
                cornerRadius: PolarRadii.card,
                box: box
            )
            : nil
        drawer?.open(
            card: item.asCard,
            anime: nil,
            origin: origin,
            initialSeason: item.season.map(Int.init),
            initialEpisode: item.episode.map(Int.init),
            initialVideoId: item.videoId
        )
    }

    var body: some View {
        Group {
            if isSelecting {
                Button {
                    onToggleSelect?()
                } label: {
                    ZStack(alignment: .topTrailing) {
                        AppleTVContinueWatchingCard(
                            title: item.name,
                            metadata: metadata,
                            imageURL: item.background ?? item.poster,
                            logoURL: effectiveLogoURL,
                            progress: item.progressFraction
                        )
                        .polarTrashSource(id: item.videoId, active: isSelecting)
                        .scaleEffect(isSelected && !reduceMotion ? 0.94 : 1.0)
                        .animation(
                            reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.24),
                            value: isSelected
                        )

                        PolarSelectCheckBadge(selected: isSelected)
                            .padding(8)
                    }
                }
                .buttonStyle(.plain)
                .accessibilityLabel(item.name)
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            } else {
                let cardShape = RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                ZStack(alignment: .topTrailing) {
                    Button {
                        openDrawer()
                    } label: {
                        AppleTVContinueWatchingCard(
                            title: item.name,
                            metadata: metadata,
                            imageURL: item.background ?? item.poster,
                            logoURL: effectiveLogoURL,
                            progress: item.progressFraction
                        )
                    }
                    .buttonStyle(PolarCardPressStyle())

                    Menu {
                        menuContent()
                    } label: {
                        ZStack(alignment: .topTrailing) {
                            Color.clear
                            Image(systemName: "ellipsis")
                                .font(.polar(13, weight: .bold, relativeTo: .caption))
                                .foregroundStyle(Color.white.opacity(0.92))
                                .frame(width: 28, height: 28)
                                .background(
                                    Color(red: 18.0 / 255.0, green: 18.0 / 255.0, blue: 20.0 / 255.0).opacity(0.68),
                                    in: Circle()
                                )
                                .overlay(
                                    Circle().strokeBorder(Color.white.opacity(0.16), lineWidth: 1)
                                )
                                .padding(.top, 8)
                                .padding(.trailing, 8)
                        }
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                    }
                    .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                    .accessibilityLabel(
                        PolarL10n.format("apple_browse.a11yMoreOptionsFor", defaultValue: "More options for %1$@", item.name)
                    )
                    .accessibilityHint(
                        PolarL10n.string("apple_browse.a11yCardMenuHint", defaultValue: "Shows playback and library actions")
                    )
                }
                .contentShape(.contextMenuPreview, cardShape)
                .trackScreenFrame(box)
                .opacity(box.hidden ? 0 : 1)
                .contextMenu {
                    menuContent()
                }
            }
        }
        .task(id: item.metaId) {
            if let cached = LibraryLogoCache.urls[item.metaId] {
                resolvedLogoURL = cached
                return
            }
            guard resolvedLogoURL == nil, let client = model.client else { return }
            if let meta = try? await client.meta(kind: item.kind, id: item.metaId),
               let logo = meta.card.logo, !logo.isEmpty {
                LibraryLogoCache.urls[item.metaId] = logo
                resolvedLogoURL = logo
            }
        }
    }
}

/// High-contrast section switcher pill style: preserves Polarity's monochrome r10 bar in Dark Mode
/// and uses solid `pillLight` (`#1D1D1F` + white text) vs crisp `surface` (`#FFFFFF`) in Light Mode
/// so the selected Library section stands out unmistakably.
private struct LibrarySectionPillStyle: ButtonStyle {
    let selected: Bool
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.motionReduced) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let isLight = colorScheme == .light

        let foreground: Color = if isLight {
            selected ? PolarColors.pillInk : PolarColors.ink
        } else {
            PolarColors.ink
        }

        let fill: Color = if isLight {
            selected ? PolarColors.pillLight : PolarColors.surface
        } else {
            selected ? PolarColors.ink.opacity(0.24) : PolarColors.ink.opacity(0.16)
        }

        let borderColor: Color = if isLight {
            selected ? Color.clear : PolarColors.hairlineStrong
        } else {
            selected ? PolarColors.ink.opacity(0.60) : PolarColors.ink.opacity(0.13)
        }

        let borderWidth: CGFloat = selected && !isLight ? 1.2 : 1

        configuration.label
            .polarText(.chip)
            .foregroundStyle(foreground)
            .padding(.horizontal, 15)
            .frame(minHeight: 44)
            .background(fill, in: shape)
            .overlay {
                if !isLight {
                    shape.strokeBorder(
                        LinearGradient(
                            colors: [PolarColors.ink.opacity(selected ? 0.22 : 0.16), .clear],
                            startPoint: .top,
                            endPoint: UnitPoint(x: 0.5, y: 0.35)
                        ),
                        lineWidth: 0.75
                    )
                }
            }
            .overlay(
                shape.strokeBorder(borderColor, lineWidth: borderWidth)
            )
            .scaleEffect(!reduceMotion && configuration.isPressed ? 0.96 : 1.0)
            .opacity(configuration.isPressed ? 0.85 : 1.0)
            .animation(reduceMotion ? nil : .spring(duration: 0.18, bounce: 0), value: configuration.isPressed)
    }
}
