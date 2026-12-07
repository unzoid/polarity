import PolarKit
import SwiftUI

/// Full Library screen with Saved, Watching, History, Playlists, Offline Downloads, Local Files,
/// search/filtering/sorting, grid/list toggle, batch selection, profile switcher, and Calendar access.
struct LibraryView: View {
    @Bindable var model: AppModel
    @State private var section: LibrarySection = .saved
    @State private var sectionEdge: Edge = .trailing
    @Namespace private var sectionPill
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.polarAccent) private var accent

    // Search, filter, sort & layout
    @State private var searchQuery = ""
    @State private var kindFilter: KindFilter = .all
    @State private var sortOrder: LibrarySort = .recent
    @State private var displayMode: DisplayMode = .grid

    // Selection / batch mode
    @State private var isSelecting = false
    @State private var selectedIDs: Set<String> = []
    @State private var confirmingBatchAction = false

    // Playlists state
    @State private var showingNewPlaylist = false
    @State private var newPlaylistName = ""
    @State private var renamingPlaylist: PlaylistRecord?
    @State private var renamePlaylistText = ""
    @State private var playlistToDelete: PlaylistRecord?
    @State private var playlistPickerTarget: CardSheetTarget?
    @State private var playlistError: String?

    // Navigation & downloads state
    @State private var showingCalendar = false
    @State private var downloadToDelete: OfflineDownload?
    @State private var confirmingDeleteWatchedDownloads = false

    // Local files & playback state
    @State private var showingFileImporter = false
    @State private var localFileToRemove: LocalMediaFile?
    @State private var localFileToRename: LocalMediaFile?
    @State private var renameLocalFileText = ""
    @State private var activePlayback: PlaybackSessionRequest?
    @State private var activeSecurityStop: (() -> Void)?
    @State private var localFileError: String?

    // Haptics
    @State private var feedbackCount = 0

    enum LibrarySection: String, CaseIterable, Identifiable {
        case saved = "Saved"
        case watching = "Watching"
        case history = "History"
        case playlists = "Playlists"
        case downloads = "Downloads"
        case localFiles = "Local Files"

        var id: String { rawValue }
    }

    private enum KindFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case movie = "Movies"
        case series = "Series"
        var id: String { rawValue }
    }

    private enum LibrarySort: String, CaseIterable, Identifiable {
        case recent = "Most Recent"
        case titleAsc = "Title A–Z"
        case titleDesc = "Title Z–A"
        case sizeDesc = "Largest First"

        var id: String { rawValue }
    }

    private enum DisplayMode: String {
        case grid
        case list
    }

    private struct CardSheetTarget: Identifiable {
        let card: Card
        var id: String { card.id }
    }

    /// Poster columns sized by Settings → Appearance → Card Size.
    private var columns: [GridItem] {
        let min = cardStyle.posterWidth - 2
        return [GridItem(.adaptive(minimum: min, maximum: min * 1.5), spacing: 12)]
    }

    private var activeDownloads: [OfflineDownload] {
        model.downloads.filter { $0.state == .downloading }
    }

    private var trimmedQuery: String {
        searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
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
        case .saved, .watching, .history: true
        default: false
        }
    }

    private var supportsBatchSelection: Bool {
        switch section {
        case .saved: !filteredSaved.isEmpty
        case .history: !filteredHistory.isEmpty
        case .playlists: !filteredPlaylists.isEmpty
        case .downloads: !filteredDownloads.isEmpty
        case .watching, .localFiles: false
        }
    }

    var body: some View {
        libraryBody
            .onChange(of: model.pendingLibrarySection, initial: true) { _, next in
                guard let next, let wanted = LibrarySection(rawValue: next) else { return }
                section = wanted
                model.pendingLibrarySection = nil
            }
            .onChange(of: section) { _, _ in
                isSelecting = false
                selectedIDs.removeAll()
                if !availableSortOptions.contains(sortOrder) {
                    sortOrder = .recent
                }
            }
    }

    private var libraryBody: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: PolarSpacing.sm) {
                sectionPillBar

                if section != .downloads, !activeDownloads.isEmpty {
                    activeDownloadsStrip
                        .padding(.horizontal, PolarSpacing.md)
                }

                if showsKindFilter && kindFilter != .all {
                    activeFilterChip
                        .padding(.horizontal, PolarSpacing.md)
                }

                ZStack(alignment: .topLeading) {
                    sectionContent
                        .id(section)
                        .transition(.polarSwap(from: sectionEdge, reduced: reduceMotion))
                }
                .frame(maxWidth: .infinity, alignment: .topLeading)
            }
        }
        .searchable(
            text: $searchQuery,
            placement: .navigationBarDrawer(displayMode: .automatic),
            prompt: "Search \(section.rawValue)"
        )
        .scrollDismissesKeyboard(.interactively)
        .sensoryFeedback(.selection, trigger: section)
        .sensoryFeedback(.selection, trigger: feedbackCount)
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(isSelecting ? "\(selectedIDs.count) Selected" : "Library")
        .navigationBarTitleDisplayMode(isSelecting ? .inline : .large)
        .navigationDestination(isPresented: $showingCalendar) {
            CalendarView(model: model)
        }
        .toolbar {
            if isSelecting {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Cancel") {
                        isSelecting = false
                        selectedIDs.removeAll()
                        feedbackCount += 1
                    }
                    .foregroundStyle(PolarColors.ink)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    let allIDs = currentSectionSelectableIDs
                    let allSelected = !allIDs.isEmpty && selectedIDs.count == allIDs.count
                    Button(allSelected ? "Deselect All" : "Select All") {
                        if allSelected {
                            selectedIDs.removeAll()
                        } else {
                            selectedIDs = Set(allIDs)
                        }
                        feedbackCount += 1
                    }
                    .foregroundStyle(PolarColors.ink)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button(
                        selectedIDs.isEmpty ? batchDeleteShortLabel : "\(batchDeleteShortLabel) (\(selectedIDs.count))",
                        role: .destructive
                    ) {
                        confirmingBatchAction = true
                    }
                    .disabled(selectedIDs.isEmpty)
                    .tint(.red)
                }
            } else {
                ToolbarItem(placement: .topBarLeading) {
                    profileHeaderButton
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
                    }
                    .accessibilityLabel("Settings")
                }
            }
        }
        .refreshable {
            await model.syncNow()
            model.reloadLocalState()
        }
        .alert("New Playlist", isPresented: $showingNewPlaylist) {
            TextField("Playlist Name", text: $newPlaylistName)
            Button("Create") {
                let trimmed = String(newPlaylistName.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
                if !trimmed.isEmpty {
                    do {
                        _ = try model.createPlaylist(name: trimmed)
                        playlistError = nil
                        feedbackCount += 1
                    } catch {
                        playlistError = error.localizedDescription
                    }
                }
                newPlaylistName = ""
            }
            Button("Cancel", role: .cancel) { newPlaylistName = "" }
        } message: {
            Text("Create a custom list synced across your signed-in devices.")
        }
        .alert("Rename Playlist", isPresented: Binding(
            get: { renamingPlaylist != nil },
            set: { if !$0 { renamingPlaylist = nil } }
        )) {
            TextField("Playlist Name", text: $renamePlaylistText)
            Button("Save") {
                if let target = renamingPlaylist {
                    let trimmed = String(renamePlaylistText.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
                    if !trimmed.isEmpty {
                        do {
                            try model.renamePlaylist(id: target.id, name: trimmed)
                            playlistError = nil
                            feedbackCount += 1
                        } catch {
                            playlistError = error.localizedDescription
                        }
                    }
                }
                renamingPlaylist = nil
            }
            Button("Cancel", role: .cancel) { renamingPlaylist = nil }
        }
        .alert("Rename Local File", isPresented: Binding(
            get: { localFileToRename != nil },
            set: { if !$0 { localFileToRename = nil } }
        )) {
            TextField("Display Name", text: $renameLocalFileText)
            Button("Save") {
                if let file = localFileToRename {
                    let trimmed = renameLocalFileText.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !trimmed.isEmpty {
                        model.localFiles.rename(id: file.id, to: trimmed)
                        feedbackCount += 1
                    }
                }
                localFileToRename = nil
            }
            Button("Cancel", role: .cancel) { localFileToRename = nil }
        }
        .confirmationDialog(
            "Delete \"\(playlistToDelete?.name ?? "Playlist")\"?",
            isPresented: Binding(
                get: { playlistToDelete != nil },
                set: { if !$0 { playlistToDelete = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button("Delete Playlist", role: .destructive) {
                if let target = playlistToDelete {
                    do {
                        try model.deletePlaylist(id: target.id)
                        playlistError = nil
                        feedbackCount += 1
                    } catch {
                        playlistError = error.localizedDescription
                    }
                }
                playlistToDelete = nil
            }
            Button("Cancel", role: .cancel) { playlistToDelete = nil }
        } message: {
            Text("Deleting a playlist doesn't remove its titles from your Watchlist or History.")
        }
        .confirmationDialog(
            "Delete Download?",
            isPresented: Binding(
                get: { downloadToDelete != nil },
                set: { if !$0 { downloadToDelete = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button("Delete Download", role: .destructive) {
                if let dl = downloadToDelete {
                    model.deleteDownload(id: dl.id)
                    feedbackCount += 1
                }
                downloadToDelete = nil
            }
            Button("Cancel", role: .cancel) { downloadToDelete = nil }
        } message: {
            if let dl = downloadToDelete {
                Text("Remove \"\(dl.name)\" from offline storage on this device?")
            }
        }
        .confirmationDialog(
            "Delete All Watched Downloads?",
            isPresented: $confirmingDeleteWatchedDownloads,
            titleVisibility: .visible
        ) {
            Button("Delete \(watchedDownloadIDs.count) Watched", role: .destructive) {
                for id in watchedDownloadIDs {
                    model.deleteDownload(id: id)
                }
                feedbackCount += 1
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This removes watched offline downloads from this device to free up storage.")
        }
        .confirmationDialog(
            "Remove Local File?",
            isPresented: Binding(
                get: { localFileToRemove != nil },
                set: { if !$0 { localFileToRemove = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button("Remove from List", role: .destructive) {
                if let file = localFileToRemove {
                    model.localFiles.remove(id: file.id)
                    feedbackCount += 1
                }
                localFileToRemove = nil
            }
            Button("Cancel", role: .cancel) { localFileToRemove = nil }
        } message: {
            if let file = localFileToRemove {
                Text("Removes \"\(file.name)\" from Polarity's list. The original file in Files stays untouched.")
            }
        }
        .confirmationDialog(
            batchDeleteDialogTitle,
            isPresented: $confirmingBatchAction,
            titleVisibility: .visible
        ) {
            Button(batchDeleteButtonTitle, role: .destructive) {
                performBatchDelete()
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(batchDeleteDialogMessage)
        }
        .sheet(item: $playlistPickerTarget) { target in
            PlaylistPickerSheet(card: target.card, model: model)
                .polarityPreferences(model.settings)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .fileImporter(
            isPresented: $showingFileImporter,
            allowedContentTypes: LocalFilesManager.supportedVideoTypes,
            allowsMultipleSelection: true
        ) { result in
            switch result {
            case let .success(urls):
                _ = model.localFiles.importURLs(urls)
                localFileError = nil
                feedbackCount += 1
            case let .failure(error):
                localFileError = error.localizedDescription
            }
        }
        .fullScreenCover(item: $activePlayback, onDismiss: {
            activeSecurityStop?()
            activeSecurityStop = nil
        }) { playback in
            PlayerView(request: playback, model: model)
        }
    }

    // MARK: - Header & Navigation Controls

    private var profileHeaderButton: some View {
        Button {
            if model.accountStatus.signedIn {
                model.showingProfileSwitcher = true
            } else {
                model.showingSignIn = true
            }
        } label: {
            HStack(spacing: 6) {
                if let profile = model.activeProfile {
                    ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 26)
                    Text(profile.name)
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(1)
                } else {
                    Image(systemName: "person.crop.circle")
                        .font(.polar(.body, weight: .medium))
                        .foregroundStyle(PolarColors.ink)
                    if model.accountStatus.signedIn {
                        Text("Profiles")
                            .font(.polar(.subheadline, weight: .medium))
                            .foregroundStyle(PolarColors.ink)
                    }
                }
            }
        }
        .accessibilityLabel(model.accountStatus.signedIn ? "Switch Profile" : "Sign In")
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
                                Label(kind.rawValue, systemImage: "checkmark")
                            } else {
                                Text(kind.rawValue)
                            }
                        }
                    }
                } label: {
                    Label("Filter: \(kindFilter.rawValue)", systemImage: "line.3.horizontal.decrease.circle")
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
                                Label(option.rawValue, systemImage: "checkmark")
                            } else {
                                Text(option.rawValue)
                            }
                        }
                    }
                } label: {
                    Label("Sort: \(sortOrder.rawValue)", systemImage: "arrow.up.arrow.down")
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
                        displayMode == .grid ? "View as List" : "View as Grid",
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
                    Label("Select Items", systemImage: "checkmark.circle")
                }
            }

            if section == .playlists {
                Divider()
                Button {
                    showingNewPlaylist = true
                } label: {
                    Label("New Playlist", systemImage: "plus")
                }
                .disabled(model.playlists.count >= 100)
            } else if section == .localFiles {
                Divider()
                Button {
                    showingFileImporter = true
                } label: {
                    Label("Import Video Files", systemImage: "folder.badge.plus")
                }
            } else if section == .downloads && !watchedDownloadIDs.isEmpty {
                Divider()
                Button(role: .destructive) {
                    confirmingDeleteWatchedDownloads = true
                } label: {
                    Label("Delete All Watched (\(watchedDownloadIDs.count))", systemImage: "trash")
                }
            }

            if model.settings.showCalendar {
                Divider()
                Button {
                    showingCalendar = true
                } label: {
                    Label("Release Calendar", systemImage: "calendar")
                }
            }
        } label: {
            Image(systemName: "ellipsis.circle")
                .foregroundStyle(PolarColors.ink)
        }
        .accessibilityLabel("Library Options")
    }

    /// Quiet single-line active download progress strip — shown only while a download is actively running.
    private var activeDownloadsStrip: some View {
        let active = activeDownloads
        let received = active.reduce(UInt64(0)) { $0 + $1.received }
        let total = active.reduce(UInt64(0)) { $0 + ($1.total ?? 0) }
        let fraction = total > 0 ? min(1.0, Double(received) / Double(total)) : 0
        let first = active[0]

        return Button {
            sectionEdge = PolarMotion.edge(from: section, to: .downloads, in: LibrarySection.allCases)
            if reduceMotion {
                section = .downloads
            } else {
                withAnimation(PolarMotion.snappy) { section = .downloads }
            }
        } label: {
            HStack(spacing: 10) {
                Image(systemName: "arrow.down.circle.fill")
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.ink)
                Text(active.count == 1 ? "Downloading \(first.name)" : "Downloading \(active.count) titles")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                Spacer(minLength: 6)
                Text(total > 0 ? "\(Int((fraction * 100).rounded()))%" : "Starting…")
                    .font(.polar(.caption2, weight: .semibold).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
                Image(systemName: "chevron.right")
                    .font(.polar(.caption2, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
            .background(PolarColors.surface, in: Capsule())
            .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.5))
        }
        .buttonStyle(.plain)
        .accessibilityLabel("View active downloads")
    }

    private var activeFilterChip: some View {
        Button {
            kindFilter = .all
            feedbackCount += 1
        } label: {
            HStack(spacing: 5) {
                Text(kindFilter.rawValue)
                Image(systemName: "xmark")
                    .font(.polar(10, weight: .bold))
            }
            .font(.polar(.caption, weight: .semibold))
            .foregroundStyle(PolarColors.ink)
            .padding(.horizontal, 11)
            .padding(.vertical, 6)
            .background(PolarColors.surfaceElevated, in: Capsule())
            .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.5))
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Clear \(kindFilter.rawValue) filter")
    }

    private var sectionPillBar: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(LibrarySection.allCases) { sec in
                        Button {
                            guard sec != section else { return }
                            sectionEdge = PolarMotion.edge(from: section, to: sec, in: LibrarySection.allCases)
                            if reduceMotion {
                                section = sec
                            } else {
                                withAnimation(PolarMotion.snappy) { section = sec }
                            }
                        } label: {
                            HStack(spacing: 5) {
                                Text(sec.rawValue)
                                if sec == .downloads, !activeDownloads.isEmpty {
                                    Text("\(activeDownloads.count)")
                                        .font(.polar(.caption2, weight: .bold).monospacedDigit())
                                        .padding(.horizontal, 5)
                                        .padding(.vertical, 1)
                                        .background(
                                            section == sec ? PolarColors.pillInk.opacity(0.16) : PolarColors.fill3,
                                            in: Capsule()
                                        )
                                        .foregroundStyle(section == sec ? PolarColors.pillInk : PolarColors.ink)
                                }
                            }
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(section == sec ? PolarColors.pillInk : PolarColors.inkSecondary)
                            .padding(.horizontal, 14)
                            .frame(minHeight: 40)
                            .background {
                                Capsule().fill(PolarColors.surfaceElevated)
                                if section == sec {
                                    Capsule()
                                        .fill(PolarColors.pillLight)
                                        .matchedGeometryEffect(id: "section", in: sectionPill)
                                }
                            }
                        }
                        .id(sec)
                        .polarPressable()
                        .accessibilityAddTraits(section == sec ? .isSelected : [])
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
                .padding(.vertical, PolarSpacing.xs)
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

    private var hasContentForCurrentSection: Bool {
        switch section {
        case .saved: !model.library.isEmpty
        case .watching: !model.continueWatching.isEmpty
        case .history: !model.watchHistory.isEmpty
        case .playlists: !model.playlists.isEmpty
        case .downloads: !model.downloads.isEmpty
        case .localFiles: !model.localFiles.files.isEmpty
        }
    }

    // MARK: - Filtered / Sorted Data

    private var filteredSaved: [SavedTitle] {
        let filtered = model.library.filter { item in
            switch kindFilter {
            case .all: break
            case .movie: if item.kind != "movie" { return false }
            case .series: if item.kind != "series" { return false }
            }
            if !trimmedQuery.isEmpty {
                return item.name.lowercased().contains(trimmedQuery)
            }
            return true
        }
        switch sortOrder {
        case .recent, .sizeDesc:
            return filtered.sorted { $0.addedAt > $1.addedAt }
        case .titleAsc:
            return filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        case .titleDesc:
            return filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedDescending }
        }
    }

    private func filterResumes(_ items: [Resume]) -> [Resume] {
        let filtered = items.filter { item in
            switch kindFilter {
            case .all: break
            case .movie: if item.kind != "movie" { return false }
            case .series: if item.kind != "series" { return false }
            }
            if !trimmedQuery.isEmpty {
                let haystack = [item.name, item.episodeTitle ?? "", item.episodeSubtitle ?? ""].joined(separator: " ").lowercased()
                return haystack.contains(trimmedQuery)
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

    private var filteredWatching: [Resume] { filterResumes(model.continueWatching) }
    private var filteredHistory: [Resume] { filterResumes(model.watchHistory) }

    private var filteredPlaylists: [PlaylistRecord] {
        let filtered = model.playlists.filter { list in
            guard !trimmedQuery.isEmpty else { return true }
            return list.name.lowercased().contains(trimmedQuery)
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

    private var filteredDownloads: [OfflineDownload] {
        let filtered = model.downloads.filter { dl in
            guard !trimmedQuery.isEmpty else { return true }
            let haystack = [dl.name, dl.episodeTitle ?? "", dl.episodeSubtitle ?? "", dl.quality].joined(separator: " ").lowercased()
            return haystack.contains(trimmedQuery)
        }
        switch sortOrder {
        case .recent:
            return filtered.sorted { $0.addedAt > $1.addedAt }
        case .titleAsc:
            return filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        case .titleDesc:
            return filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedDescending }
        case .sizeDesc:
            return filtered.sorted { ($0.total ?? $0.received) > ($1.total ?? $1.received) }
        }
    }

    private var filteredLocalFiles: [LocalMediaFile] {
        let filtered = model.localFiles.files.filter { file in
            guard !trimmedQuery.isEmpty else { return true }
            return file.name.lowercased().contains(trimmedQuery)
        }
        switch sortOrder {
        case .recent:
            return filtered.sorted { $0.addedAt > $1.addedAt }
        case .titleAsc:
            return filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        case .titleDesc:
            return filtered.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedDescending }
        case .sizeDesc:
            return filtered.sorted { ($0.fileSize ?? 0) > ($1.fileSize ?? 0) }
        }
    }

    private var currentSectionSelectableIDs: [String] {
        switch section {
        case .saved: filteredSaved.map(\.id)
        case .history: filteredHistory.map(\.videoId)
        case .playlists: filteredPlaylists.map(\.id)
        case .downloads: filteredDownloads.map(\.id)
        case .watching, .localFiles: []
        }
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
                totalCount: model.continueWatching.count,
                isWatchingSection: true,
                emptyTitle: "Nothing In Progress",
                emptyMessage: "Titles you start watching will appear here."
            )
        case .history:
            resumeContent(
                filteredHistory,
                totalCount: model.watchHistory.count,
                isWatchingSection: false,
                emptyTitle: "No Watch History",
                emptyMessage: "Finished movies and episodes appear here."
            )
        case .playlists:
            playlistsContent
        case .downloads:
            downloadsContent
        case .localFiles:
            localFilesContent
        }
    }

    // MARK: - Saved

    @ViewBuilder
    private var savedContent: some View {
        if model.library.isEmpty {
            PolarEmptyState(
                icon: "bookmark",
                title: "Your Watchlist Is Empty",
                message: "Save movies and series from Home, Discover, or Search to find them here.",
                actionTitle: "Find Something to Watch",
                actionIcon: "sparkles"
            ) {
                model.selectedTab = .home
            }
            .padding(.top, 28)
        } else if filteredSaved.isEmpty {
            noMatchesView
        } else if displayMode == .list {
            LazyVStack(spacing: 10) {
                ForEach(filteredSaved, id: \.id) { saved in
                    savedListRow(saved)
                }
            }
            .padding(PolarSpacing.md)
        } else {
            LazyVGrid(columns: columns, spacing: 14) {
                ForEach(filteredSaved, id: \.id) { saved in
                    let card = saved.asCard
                    if isSelecting {
                        selectableOverlay(id: saved.id) {
                            PosterCard(card: card, isSaved: false)
                        }
                    } else {
                        TitleDrawerButton(card: card, imageURL: card.poster ?? card.background, cornerRadius: PolarRadii.card) {
                            PosterCard(card: card, isSaved: false)
                        }
                        .contextMenu {
                            CardContextMenu(card: card, model: model)
                            Button {
                                playlistPickerTarget = CardSheetTarget(card: card)
                            } label: {
                                Label("Add to Playlist…", systemImage: "text.badge.plus")
                            }
                        }
                    }
                }
            }
            .padding(PolarSpacing.md)
        }
    }

    private func savedListRow(_ saved: SavedTitle) -> some View {
        let card = saved.asCard
        let content = HStack(spacing: 12) {
            if isSelecting {
                selectionCheckbox(id: saved.id)
            }
            PolarImage(url: card.poster, maxPixelSize: 180)
                .frame(width: 44, height: 66)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            VStack(alignment: .leading, spacing: 3) {
                Text(saved.name)
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(2)
                Text(saved.kind == "series" ? "Series" : "Movie")
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            Spacer()
            if !isSelecting {
                Image(systemName: "chevron.right")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
        }
        .padding(10)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))

        return Group {
            if isSelecting {
                Button {
                    toggleSelection(saved.id)
                } label: {
                    content
                }
                .buttonStyle(.plain)
            } else {
                TitleDrawerButton(card: card, imageURL: card.poster, cornerRadius: 6) {
                    content
                }
                .contextMenu {
                    CardContextMenu(card: card, model: model)
                    Button {
                        playlistPickerTarget = CardSheetTarget(card: card)
                    } label: {
                        Label("Add to Playlist…", systemImage: "text.badge.plus")
                    }
                }
            }
        }
    }

    // MARK: - Watching / History

    @ViewBuilder
    private func resumeContent(
        _ items: [Resume],
        totalCount: Int,
        isWatchingSection: Bool,
        emptyTitle: String,
        emptyMessage: String
    ) -> some View {
        if totalCount == 0 {
            PolarEmptyState(
                icon: "clock.arrow.circlepath",
                title: emptyTitle,
                message: emptyMessage,
                actionTitle: "Browse Home",
                actionIcon: "house.fill"
            ) {
                model.selectedTab = .home
            }
            .padding(.top, 28)
        } else if items.isEmpty {
            noMatchesView
        } else if displayMode == .list {
            LazyVStack(spacing: 10) {
                ForEach(items, id: \.videoId) { item in
                    resumeListRow(item, isWatchingSection: isWatchingSection)
                }
            }
            .padding(PolarSpacing.md)
        } else {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 260, maximum: 420), spacing: 14)], spacing: 16) {
                ForEach(items, id: \.videoId) { item in
                    let selecting = isSelecting && !isWatchingSection
                    LibraryWatchingCard(
                        item: item,
                        model: model,
                        isWatchingSection: isWatchingSection,
                        isSelecting: selecting,
                        isSelected: selecting && selectedIDs.contains(item.videoId),
                        onToggleSelect: { toggleSelection(item.videoId) }
                    ) {
                        resumeContextMenu(item, isWatchingSection: isWatchingSection)
                    }
                }
            }
            .padding(PolarSpacing.md)
        }
    }

    private func resumeListRow(_ item: Resume, isWatchingSection: Bool) -> some View {
        let subtitle = resumeSubtitle(item, isWatchingSection: isWatchingSection)
        let rowBody = HStack(spacing: 12) {
            if isSelecting && !isWatchingSection {
                selectionCheckbox(id: item.videoId)
            }
            PolarImage(url: item.background ?? item.poster, maxPixelSize: 260)
                .frame(width: 96, height: 54)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            VStack(alignment: .leading, spacing: 4) {
                Text(item.name)
                    .font(.polar(.subheadline, weight: .semibold))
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
                Image(systemName: "chevron.right")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
        }
        .padding(10)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))

        return Group {
            if isSelecting && !isWatchingSection {
                Button {
                    toggleSelection(item.videoId)
                } label: {
                    rowBody
                }
                .buttonStyle(.plain)
            } else {
                TitleDrawerButton(card: item.asCard, imageURL: item.background ?? item.poster, cornerRadius: 8) {
                    rowBody
                }
                .contextMenu {
                    resumeContextMenu(item, isWatchingSection: isWatchingSection)
                }
            }
        }
    }

    @ViewBuilder
    private func resumeContextMenu(_ item: Resume, isWatchingSection: Bool) -> some View {
        let card = item.asCard
        CardContextMenu(card: card, model: model)
        Button {
            playlistPickerTarget = CardSheetTarget(card: card)
        } label: {
            Label("Add to Playlist…", systemImage: "text.badge.plus")
        }
        Divider()
        if isWatchingSection {
            Button {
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
                    updatedAt: item.updatedAt
                )
                model.markWatched(resume: completed)
                feedbackCount += 1
            } label: {
                Label("Mark as Watched", systemImage: "checkmark.circle")
            }
        }
        Button(role: .destructive) {
            if isWatchingSection {
                model.removeFromContinueWatching(metaId: item.metaId)
            } else {
                model.markUnwatched(videoId: item.videoId)
            }
            feedbackCount += 1
        } label: {
            Label(isWatchingSection ? "Remove from Continue Watching" : "Mark as Unwatched", systemImage: "eye.slash")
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
                let mins = Int(remaining / 60)
                if mins >= 60 {
                    parts.append("\(mins / 60)h \(mins % 60)m left")
                } else {
                    parts.append("\(mins)m left")
                }
            } else if remaining > 0 {
                parts.append("<1m left")
            }
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    // MARK: - Playlists

    private var playlistsContent: some View {
        VStack(alignment: .leading, spacing: PolarSpacing.md) {
            if !model.playlists.isEmpty {
                HStack {
                    Text("\(model.playlists.count) Playlist\(model.playlists.count == 1 ? "" : "s")")
                        .font(.polar(.subheadline, weight: .medium).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                    Spacer()
                    Button {
                        showingNewPlaylist = true
                    } label: {
                        Label("New Playlist", systemImage: "plus")
                    }
                    .buttonStyle(PolarPrimaryPillButtonStyle())
                    .disabled(model.playlists.count >= 100)
                }
                .padding(.horizontal, PolarSpacing.md)
                .padding(.top, PolarSpacing.xs)
            }

            if let playlistError {
                inlineErrorBanner(playlistError) { self.playlistError = nil }
                    .padding(.horizontal, PolarSpacing.md)
            }

            if model.playlists.isEmpty {
                PolarEmptyState(
                    icon: "text.badge.plus",
                    title: "No Playlists Yet",
                    message: "Create curated lists of movies and series — synced across your signed-in devices.",
                    actionTitle: "Create Playlist",
                    actionIcon: "plus"
                ) {
                    showingNewPlaylist = true
                }
                .padding(.top, 28)
            } else if filteredPlaylists.isEmpty {
                noMatchesView
            } else {
                LazyVStack(spacing: 10) {
                    ForEach(filteredPlaylists, id: \.id) { playlist in
                        playlistRow(playlist)
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }
        .padding(.bottom, PolarSpacing.xl)
    }

    private func playlistRow(_ playlist: PlaylistRecord) -> some View {
        let rowContent = HStack(spacing: 12) {
            if isSelecting {
                selectionCheckbox(id: playlist.id)
            }
            PlaylistCoverCollage(items: playlist.items, size: 58, cornerRadius: 10)
            VStack(alignment: .leading, spacing: 3) {
                Text(playlist.name)
                    .font(.polar(.headline))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                Text(playlistSummaryText(playlist.items))
                    .font(.polar(.caption).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            Spacer()
            if !isSelecting {
                Menu {
                    Button {
                        renamePlaylistText = playlist.name
                        renamingPlaylist = playlist
                    } label: {
                        Label("Rename", systemImage: "pencil")
                    }
                    Button(role: .destructive) {
                        playlistToDelete = playlist
                    } label: {
                        Label("Delete Playlist", systemImage: "trash")
                    }
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("Options for \(playlist.name)")

                Image(systemName: "chevron.right")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
        }
        .padding(12)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )

        return Group {
            if isSelecting {
                Button {
                    toggleSelection(playlist.id)
                } label: {
                    rowContent
                }
                .buttonStyle(.plain)
            } else {
                NavigationLink(value: playlist) {
                    rowContent
                }
                .buttonStyle(.plain)
                .contextMenu {
                    Button {
                        renamePlaylistText = playlist.name
                        renamingPlaylist = playlist
                    } label: {
                        Label("Rename Playlist", systemImage: "pencil")
                    }
                    Button(role: .destructive) {
                        playlistToDelete = playlist
                    } label: {
                        Label("Delete Playlist", systemImage: "trash")
                    }
                }
            }
        }
    }

    // MARK: - Offline Downloads

    private var watchedVideoIDs: Set<String> {
        var ids = Set<String>()
        for r in model.watchHistory where r.progressFraction >= PolarWatched.threshold {
            ids.insert(r.videoId)
        }
        return ids
    }

    private var watchedDownloadIDs: [String] {
        let watched = watchedVideoIDs
        return model.downloads.filter { $0.state == .done && watched.contains($0.id) }.map(\.id)
    }

    private var freeDeviceBytes: Int64? {
        let url = URL(fileURLWithPath: NSHomeDirectory())
        let values = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return values?.volumeAvailableCapacityForImportantUsage
    }

    private func resumePosition(for dl: OfflineDownload) -> Double {
        let pos = model.progressForVideo(metaId: dl.metaId, videoId: dl.id)
        if pos > 5 {
            return pos
        }
        if let match = model.continueWatching.first(where: { $0.videoId == dl.id }),
           match.position > 5 && match.progressFraction < PolarWatched.threshold {
            return match.position
        }
        return 0
    }

    private var downloadsContent: some View {
        let inProgress = filteredDownloads.filter { $0.state != .done }
        let completed = filteredDownloads.filter { $0.state == .done }

        return VStack(alignment: .leading, spacing: PolarSpacing.md) {
            if !model.downloads.isEmpty, let storage = model.downloadsStorage {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 12) {
                        Image(systemName: "internaldrive")
                            .font(.polar(.title3))
                            .foregroundStyle(PolarColors.inkSecondary)
                        VStack(alignment: .leading, spacing: 2) {
                            HStack(spacing: 6) {
                                Text(ByteCountFormatter.string(fromByteCount: Int64(storage.usedBytes), countStyle: .file))
                                    .font(.polar(.headline).monospacedDigit())
                                    .foregroundStyle(PolarColors.ink)
                                if let free = freeDeviceBytes {
                                    Text("· \(ByteCountFormatter.string(fromByteCount: free, countStyle: .file)) free")
                                        .font(.polar(.caption).monospacedDigit())
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                            }
                            Text("\(storage.completedCount) ready offline · \(storage.activeCount) downloading · Excluded from iCloud backup")
                                .font(.polar(.caption).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                        Spacer()
                    }

                    if !watchedDownloadIDs.isEmpty && !isSelecting {
                        Button(role: .destructive) {
                            confirmingDeleteWatchedDownloads = true
                        } label: {
                            Label("Delete All Watched (\(watchedDownloadIDs.count))", systemImage: "trash")
                                .font(.polar(.caption, weight: .semibold))
                        }
                        .buttonStyle(.bordered)
                        .tint(.red)
                        .frame(minHeight: 40)
                    }
                }
                .padding(14)
                .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                )
                .padding(.horizontal, PolarSpacing.md)
                .padding(.top, PolarSpacing.xs)
            }

            if model.downloads.isEmpty {
                PolarEmptyState(
                    icon: "arrow.down.circle",
                    title: "No Offline Downloads",
                    message: "Download movies or episodes from any title's Sources sheet to watch offline in Airplane Mode.",
                    actionTitle: "Browse Home",
                    actionIcon: "house.fill"
                ) {
                    model.selectedTab = .home
                }
                .padding(.top, 28)
            } else if filteredDownloads.isEmpty {
                noMatchesView
            } else {
                if !inProgress.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("In Progress (\(inProgress.count))")
                            .font(.polar(.subheadline, weight: .bold).monospacedDigit())
                            .foregroundStyle(PolarColors.inkSecondary)
                            .padding(.horizontal, PolarSpacing.md)

                        LazyVStack(spacing: 10) {
                            ForEach(inProgress, id: \.id) { dl in
                                downloadRow(dl)
                            }
                        }
                        .padding(.horizontal, PolarSpacing.md)
                    }
                }

                if !completed.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        if !inProgress.isEmpty {
                            Text("Downloaded (\(completed.count))")
                                .font(.polar(.subheadline, weight: .bold).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                                .padding(.horizontal, PolarSpacing.md)
                        }

                        LazyVStack(spacing: 10) {
                            ForEach(completed, id: \.id) { dl in
                                downloadRow(dl)
                            }
                        }
                        .padding(.horizontal, PolarSpacing.md)
                    }
                }
            }
        }
        .padding(.bottom, PolarSpacing.xl)
    }

    private func downloadRow(_ dl: OfflineDownload) -> some View {
        let isWatched = watchedVideoIDs.contains(dl.id)
        let savedPos = dl.state == .done ? resumePosition(for: dl) : 0

        return HStack(spacing: 12) {
            if isSelecting {
                selectionCheckbox(id: dl.id)
            }

            Button {
                if isSelecting {
                    toggleSelection(dl.id)
                } else if dl.state == .done {
                    activePlayback = dl.asPlaybackRequest(resumeAt: savedPos)
                }
            } label: {
                HStack(spacing: 12) {
                    ZStack {
                        PolarImage(url: dl.background ?? dl.poster, maxPixelSize: 260)
                            .frame(width: 84, height: 52)
                            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                        if dl.state == .done && !isSelecting {
                            Image(systemName: "play.fill")
                                .font(.polar(.caption, weight: .bold))
                                .foregroundStyle(.white)
                                .padding(7)
                                .background(Color.black.opacity(0.62), in: Circle())
                        }
                    }

                    VStack(alignment: .leading, spacing: 4) {
                        Text(dl.name)
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)

                        let metaParts: [String] = [
                            dl.episodeSubtitle,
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
                            let pct = dl.total.map { $0 > 0 ? " · \(Int((dl.progressFraction * 100).rounded()))%" : "" } ?? ""
                            Text("\(downloadBytesText(dl))\(pct)")
                                .font(.polar(.caption2).monospacedDigit())
                                .foregroundStyle(PolarColors.inkTertiary)
                        case .paused:
                            Text("Paused · \(downloadBytesText(dl))")
                                .font(.polar(.caption2).monospacedDigit())
                                .foregroundStyle(.orange)
                        case .done:
                            HStack(spacing: 6) {
                                if isWatched {
                                    Label("Watched", systemImage: "checkmark.circle.fill")
                                        .font(.polar(.caption2, weight: .semibold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                } else if savedPos > 0 {
                                    Text("Resume \(formatTimestamp(savedPos))")
                                        .font(.polar(.caption2, weight: .semibold).monospacedDigit())
                                        .foregroundStyle(PolarColors.ink)
                                } else {
                                    Text("Ready Offline")
                                        .font(.polar(.caption2, weight: .medium))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                                Text("· \(ByteCountFormatter.string(fromByteCount: Int64(dl.received), countStyle: .file))")
                                    .font(.polar(.caption2).monospacedDigit())
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                        case .failed:
                            Text(dl.error ?? "Download failed")
                                .font(.polar(.caption2))
                                .foregroundStyle(.red)
                                .lineLimit(2)
                        }
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if !isSelecting {
                HStack(spacing: 6) {
                    switch dl.state {
                    case .done:
                        Button {
                            activePlayback = dl.asPlaybackRequest(resumeAt: savedPos)
                        } label: {
                            Image(systemName: "play.circle.fill")
                                .font(.polar(.title2))
                                .foregroundStyle(PolarColors.ink)
                                .frame(width: 44, height: 44)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(savedPos > 0 ? "Resume \(dl.name)" : "Play \(dl.name)")
                    case .downloading:
                        Button {
                            model.pauseDownload(id: dl.id)
                            feedbackCount += 1
                        } label: {
                            Image(systemName: "pause.circle")
                                .font(.polar(.title2))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .frame(width: 44, height: 44)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Pause \(dl.name)")
                    case .paused, .failed:
                        Button {
                            model.resumeDownload(id: dl.id)
                            feedbackCount += 1
                        } label: {
                            Image(systemName: "arrow.clockwise.circle")
                                .font(.polar(.title2))
                                .foregroundStyle(PolarColors.ink)
                                .frame(width: 44, height: 44)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(dl.state == .failed ? "Retry \(dl.name)" : "Resume \(dl.name)")
                    }

                    Button {
                        downloadToDelete = dl
                    } label: {
                        Image(systemName: dl.state == .done ? "trash" : "xmark.circle")
                            .font(.polar(.body))
                            .foregroundStyle(PolarColors.inkTertiary)
                            .frame(width: 44, height: 44)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(dl.state == .done ? "Delete \(dl.name)" : "Cancel \(dl.name)")
                }
            }
        }
        .padding(12)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
        .contextMenu {
            if dl.state == .done {
                Button {
                    activePlayback = dl.asPlaybackRequest(resumeAt: savedPos)
                } label: {
                    Label(savedPos > 0 ? "Resume Offline" : "Play Offline", systemImage: "play.fill")
                }
                if savedPos > 0 {
                    Button {
                        activePlayback = dl.asPlaybackRequest(resumeAt: 0)
                    } label: {
                        Label("Play from Beginning", systemImage: "arrow.counterclockwise")
                    }
                }
            } else if dl.state == .downloading {
                Button {
                    model.pauseDownload(id: dl.id)
                } label: {
                    Label("Pause Download", systemImage: "pause.fill")
                }
            } else {
                Button {
                    model.resumeDownload(id: dl.id)
                } label: {
                    Label(dl.state == .failed ? "Retry Download" : "Resume Download", systemImage: "arrow.clockwise")
                }
            }
            Button(role: .destructive) {
                downloadToDelete = dl
            } label: {
                Label(dl.state == .done ? "Delete Download" : "Cancel Download", systemImage: "trash")
            }
        }
    }

    private func downloadBytesText(_ dl: OfflineDownload) -> String {
        let rec = ByteCountFormatter.string(fromByteCount: Int64(dl.received), countStyle: .file)
        if let total = dl.total, total > 0 {
            let tot = ByteCountFormatter.string(fromByteCount: Int64(total), countStyle: .file)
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
            if !model.localFiles.files.isEmpty {
                HStack {
                    Text("\(model.localFiles.files.count) Local File\(model.localFiles.files.count == 1 ? "" : "s")")
                        .font(.polar(.subheadline, weight: .medium).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                    Spacer()
                    Button {
                        showingFileImporter = true
                    } label: {
                        Label("Import", systemImage: "folder.badge.plus")
                    }
                    .buttonStyle(PolarPrimaryPillButtonStyle())
                }
                .padding(.horizontal, PolarSpacing.md)
                .padding(.top, PolarSpacing.xs)
            }

            if let localFileError {
                inlineErrorBanner(localFileError) { self.localFileError = nil }
                    .padding(.horizontal, PolarSpacing.md)
            }

            if model.localFiles.files.isEmpty {
                PolarEmptyState(
                    icon: "folder.badge.plus",
                    title: "No Local Files Added",
                    message: "Pick any video file from the iOS Files app or external storage to play directly in PolarPlayer.",
                    actionTitle: "Import Video Files",
                    actionIcon: "folder.badge.plus"
                ) {
                    showingFileImporter = true
                }
                .padding(.top, 28)
            } else if filteredLocalFiles.isEmpty {
                noMatchesView
            } else {
                LazyVStack(spacing: 10) {
                    ForEach(filteredLocalFiles) { file in
                        localFileRow(file)
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }
        .padding(.bottom, PolarSpacing.xl)
    }

    private func localFileRow(_ file: LocalMediaFile) -> some View {
        let ext = URL(fileURLWithPath: file.fallbackPath).pathExtension.uppercased()
        return HStack(spacing: 12) {
            Button {
                if let resolved = model.localFiles.resolvePlayableURL(for: file) {
                    activeSecurityStop = resolved.stopAccess
                    activePlayback = file.asPlaybackRequest(resolvedURL: resolved.url)
                } else {
                    localFileError = "Couldn't access \"\(file.name)\". Re-import it from Files."
                }
            } label: {
                HStack(spacing: 12) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .fill(PolarColors.surfaceElevated)
                            .frame(width: 48, height: 48)
                        if !ext.isEmpty {
                            Text(ext)
                                .font(.polar(.caption2, weight: .bold))
                                .foregroundStyle(PolarColors.inkSecondary)
                        } else {
                            Image(systemName: "film")
                                .font(.polar(.title3))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }

                    VStack(alignment: .leading, spacing: 3) {
                        Text(file.name)
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        HStack(spacing: 6) {
                            if let size = file.fileSize {
                                Text(ByteCountFormatter.string(fromByteCount: size, countStyle: .file))
                                    .font(.polar(.caption).monospacedDigit())
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                            Text(file.addedAt, style: .relative)
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkTertiary)
                        }
                    }
                    Spacer()
                    Image(systemName: "play.circle.fill")
                        .font(.polar(.title2))
                        .foregroundStyle(PolarColors.ink)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            Button {
                localFileToRemove = file
            } label: {
                Image(systemName: "trash")
                    .font(.polar(.body))
                    .foregroundStyle(PolarColors.inkTertiary)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Remove \(file.name)")
        }
        .padding(12)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
        .contextMenu {
            Button {
                renameLocalFileText = file.name
                localFileToRename = file
            } label: {
                Label("Rename", systemImage: "pencil")
            }
            Button(role: .destructive) {
                localFileToRemove = file
            } label: {
                Label("Remove from List", systemImage: "trash")
            }
        }
    }

    // MARK: - Selection & Shared Helpers

    private func toggleSelection(_ id: String) {
        if selectedIDs.contains(id) {
            selectedIDs.remove(id)
        } else {
            selectedIDs.insert(id)
        }
        feedbackCount += 1
    }

    private func selectionCheckbox(id: String) -> some View {
        let selected = selectedIDs.contains(id)
        return Image(systemName: selected ? "checkmark.circle.fill" : "circle")
            .font(.polar(.title3))
            .foregroundStyle(selected ? PolarColors.ink : PolarColors.inkSecondary)
    }

    private func selectableOverlay<Content: View>(id: String, @ViewBuilder content: () -> Content) -> some View {
        let selected = selectedIDs.contains(id)
        return Button {
            toggleSelection(id)
        } label: {
            ZStack(alignment: .topLeading) {
                content()
                    .opacity(selected ? 0.82 : 1.0)
                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                    .font(.polar(.title3))
                    .foregroundStyle(.white)
                    .padding(6)
                    .background(Color.black.opacity(0.55), in: Circle())
                    .padding(6)
            }
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                    .strokeBorder(selected ? PolarColors.ink : .clear, lineWidth: 2)
            )
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private var batchDeleteShortLabel: String {
        switch section {
        case .saved: "Remove"
        case .history: "Mark Unwatched"
        case .playlists, .downloads: "Delete"
        case .watching, .localFiles: "Remove"
        }
    }

    private var batchDeleteDialogTitle: String {
        let n = selectedIDs.count
        switch section {
        case .saved: return "Remove \(n) Title\(n == 1 ? "" : "s") from Watchlist?"
        case .history: return "Mark \(n) Item\(n == 1 ? "" : "s") Unwatched?"
        case .playlists: return "Delete \(n) Playlist\(n == 1 ? "" : "s")?"
        case .downloads: return "Delete \(n) Download\(n == 1 ? "" : "s")?"
        default: return "Remove Selected?"
        }
    }

    private var batchDeleteButtonTitle: String {
        let n = selectedIDs.count
        switch section {
        case .saved: return "Remove \(n)"
        case .history: return "Mark \(n) Unwatched"
        case .playlists, .downloads: return "Delete \(n)"
        default: return "Remove \(n)"
        }
    }

    private var batchDeleteDialogMessage: String {
        switch section {
        case .playlists:
            return "Deleting playlists doesn't remove their titles from your Watchlist or History."
        case .downloads:
            return "Selected offline files will be removed from this device."
        default:
            return "This updates your library for the active profile."
        }
    }

    private func performBatchDelete() {
        let ids = selectedIDs
        switch section {
        case .saved:
            let targets = model.library.filter { ids.contains($0.id) }
            for item in targets {
                model.toggleLibrary(card: item.asCard)
            }
        case .history:
            for videoId in ids {
                model.markUnwatched(videoId: videoId)
            }
        case .playlists:
            for id in ids {
                do {
                    try model.deletePlaylist(id: id)
                } catch {
                    playlistError = error.localizedDescription
                }
            }
        case .downloads:
            for id in ids {
                model.deleteDownload(id: id)
            }
        case .watching, .localFiles:
            break
        }
        selectedIDs.removeAll()
        isSelecting = false
        feedbackCount += 1
    }

    private var noMatchesView: some View {
        PolarEmptyState(
            icon: "magnifyingglass",
            title: "No Matching Items",
            message: "Nothing in \(section.rawValue) matches your current search or filter.",
            compact: true,
            actionTitle: "Clear Filters"
        ) {
            searchQuery = ""
            kindFilter = .all
        }
        .padding(.top, 20)
    }

    private func inlineErrorBanner(_ message: String, onDismiss: @escaping () -> Void) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.red)
            Text(message)
                .font(.polar(.caption))
                .foregroundStyle(.red)
            Spacer()
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.polar(.caption2, weight: .bold))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Dismiss Error")
        }
        .padding(10)
        .background(Color.red.opacity(0.12), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}

/// Apple TV progressive-blur card for Library → Watching & History, with lazy title logo
/// lookup, matched-frame drawer opening, trailing `•••` menu, and top-trailing selection overlay.
private struct LibraryWatchingCard<MenuContent: View>: View {
    let item: Resume
    @Bindable var model: AppModel
    var isWatchingSection: Bool = true
    var isSelecting: Bool = false
    var isSelected: Bool = false
    var onToggleSelect: (() -> Void)? = nil
    @ViewBuilder let menuContent: () -> MenuContent

    @Environment(\.titleDrawer) private var drawer
    @State private var box = ScreenFrameBox()
    @State private var resolvedLogoURL: String?

    private var metadata: String {
        if !isWatchingSection {
            let isCompleted = item.progressFraction >= 0.9 || item.duration <= 0 || item.position >= item.duration
            if isCompleted {
                if let season = item.season, let episode = item.episode {
                    return "S\(season), E\(episode) · Watched"
                }
                return "Watched"
            }
        }
        let formatted = AppleTVContinueWatchingCard<EmptyView>.formatMetadata(
            season: item.season,
            episode: item.episode,
            position: item.position,
            duration: item.duration
        )
        return formatted.isEmpty && !isWatchingSection ? "Watched" : formatted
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
                            logoURL: resolvedLogoURL,
                            progress: item.progressFraction
                        )
                        .opacity(isSelected ? 0.84 : 1.0)

                        Image(systemName: isSelected ? "checkmark.circle.fill" : "circle")
                            .font(.polar(.title3))
                            .foregroundStyle(.white)
                            .padding(6)
                            .background(Color.black.opacity(0.6), in: Circle())
                            .padding(10)
                    }
                    .overlay(
                        RoundedRectangle(cornerRadius: 16, style: .continuous)
                            .strokeBorder(isSelected ? PolarColors.ink : .clear, lineWidth: 2)
                    )
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            } else {
                AppleTVContinueWatchingCard(
                    title: item.name,
                    metadata: metadata,
                    imageURL: item.background ?? item.poster,
                    logoURL: resolvedLogoURL,
                    progress: item.progressFraction,
                    menuContent: menuContent
                )
                .trackScreenFrame(box)
                .opacity(box.hidden ? 0 : 1)
                .onTapGesture {
                    PolarHaptics.impact(.light, intensity: 0.65)
                    let frame = box.artFrame.width > 1 ? box.artFrame : box.frame
                    let origin = frame.width > 1 && frame.height > 1
                        ? TitleDrawerOrigin(
                            frame: frame,
                            imageURL: item.background ?? item.poster,
                            cornerRadius: 16,
                            box: box
                        )
                        : nil
                    drawer?.open(card: item.asCard, anime: nil, origin: origin)
                }
                .contextMenu {
                    menuContent()
                }
            }
        }
        .task(id: item.metaId) {
            guard resolvedLogoURL == nil, let client = model.client else { return }
            if let meta = try? await client.meta(kind: item.kind, id: item.metaId),
               let logo = meta.card.logo, !logo.isEmpty {
                resolvedLogoURL = logo
            }
        }
    }
}
