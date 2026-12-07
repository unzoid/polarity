import PolarKit
import SwiftUI

/// Formats a playlist's contents as "3 movies · 2 shows", "4 movies", or "Empty" (matching `src/components/Playlists.tsx`).
func playlistSummaryText(_ items: [PlaylistEntry]) -> String {
    guard !items.isEmpty else { return "Empty" }
    let movies = items.filter { $0.kind == "movie" }.count
    let shows = items.filter { $0.kind == "series" }.count
    func plural(_ n: Int, _ one: String, _ many: String) -> String {
        "\(n) \(n == 1 ? one : many)"
    }
    if movies > 0 && shows > 0 {
        return "\(plural(movies, "movie", "movies")) · \(plural(shows, "show", "shows"))"
    }
    if movies == items.count {
        return plural(movies, "movie", "movies")
    }
    if shows == items.count {
        return plural(shows, "show", "shows")
    }
    return plural(items.count, "title", "titles")
}

/// 2×2 poster art mosaic for playlists (up to 4 posters, matching `PhoneMy.tsx` `PlaylistCard`).
struct PlaylistCoverCollage: View {
    let items: [PlaylistEntry]
    var size: CGFloat = 56
    var cornerRadius: CGFloat = 10

    private var posters: [String] {
        var urls: [String] = []
        for item in items {
            if let poster = item.poster, !poster.isEmpty {
                urls.append(poster)
                if urls.count == 4 { break }
            }
        }
        return urls
    }

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .fill(PolarColors.surfaceElevated)

            switch posters.count {
            case 0:
                Image(systemName: "film.stack")
                    .font(.polar(size * 0.36, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
            case 1:
                PolarImage(url: posters[0], maxPixelSize: Int(size * 3))
                    .frame(width: size, height: size)
                    .clipped()
            case 2:
                HStack(spacing: 1) {
                    PolarImage(url: posters[0], maxPixelSize: Int(size * 2))
                        .frame(width: size / 2, height: size)
                        .clipped()
                    PolarImage(url: posters[1], maxPixelSize: Int(size * 2))
                        .frame(width: size / 2, height: size)
                        .clipped()
                }
            case 3:
                HStack(spacing: 1) {
                    PolarImage(url: posters[0], maxPixelSize: Int(size * 2))
                        .frame(width: size / 2, height: size)
                        .clipped()
                    VStack(spacing: 1) {
                        PolarImage(url: posters[1], maxPixelSize: Int(size * 1.5))
                            .frame(width: size / 2, height: size / 2)
                            .clipped()
                        PolarImage(url: posters[2], maxPixelSize: Int(size * 1.5))
                            .frame(width: size / 2, height: size / 2)
                            .clipped()
                    }
                }
            default:
                let half = size / 2
                VStack(spacing: 1) {
                    HStack(spacing: 1) {
                        PolarImage(url: posters[0], maxPixelSize: Int(size * 1.5))
                            .frame(width: half, height: half)
                            .clipped()
                        PolarImage(url: posters[1], maxPixelSize: Int(size * 1.5))
                            .frame(width: half, height: half)
                            .clipped()
                    }
                    HStack(spacing: 1) {
                        PolarImage(url: posters[2], maxPixelSize: Int(size * 1.5))
                            .frame(width: half, height: half)
                            .clipped()
                        PolarImage(url: posters[3], maxPixelSize: Int(size * 1.5))
                            .frame(width: half, height: half)
                            .clipped()
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
        .accessibilityHidden(true)
    }
}

/// Displays a single playlist with cover mosaic header, grid/list modes, native drag-to-reorder,
/// swipe-to-remove, Watchlist quick-add, share, rename, and confirmed delete.
struct PlaylistDetailView: View {
    let playlistId: String
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion

    @State private var showingRename = false
    @State private var renameText = ""
    @State private var confirmingDelete = false
    @State private var showingAddTitles = false
    @State private var viewMode: DisplayMode = .list
    @State private var searchQuery = ""
    @State private var kindFilter: KindFilter = .all
    @State private var errorMessage: String?
    @State private var feedbackCount = 0

    private enum DisplayMode: String {
        case list
        case grid
    }

    private enum KindFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case movie = "Movies"
        case series = "Series"
        var id: String { rawValue }
    }

    private var playlist: PlaylistRecord? {
        model.playlists.first { $0.id == playlistId }
    }

    private var isFiltered: Bool {
        kindFilter != .all || !searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func filteredItems(in playlist: PlaylistRecord) -> [PlaylistEntry] {
        let query = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return playlist.items.filter { entry in
            switch kindFilter {
            case .all: break
            case .movie: if entry.kind != "movie" { return false }
            case .series: if entry.kind != "series" { return false }
            }
            if !query.isEmpty {
                let name = (entry.name ?? entry.id).lowercased()
                return name.contains(query)
            }
            return true
        }
    }

    private func shareText(for playlist: PlaylistRecord) -> String {
        let lines = playlist.items.enumerated().map { idx, entry in
            let title = entry.name ?? entry.id
            let tag = entry.kind == "series" ? "Series" : "Movie"
            return "\(idx + 1). \(title) (\(tag))"
        }
        return "\(playlist.name) (\(playlistSummaryText(playlist.items)))\n\n" + lines.joined(separator: "\n")
    }

    private var gridColumns: [GridItem] {
        let min = cardStyle.posterWidth - 2
        return [GridItem(.adaptive(minimum: min, maximum: min * 1.5), spacing: 12)]
    }

    var body: some View {
        Group {
            if let playlist {
                let items = filteredItems(in: playlist)

                if playlist.items.isEmpty {
                    ScrollView {
                        VStack(spacing: PolarSpacing.lg) {
                            headerCard(playlist)
                            PolarEmptyState(
                                icon: "film.stack",
                                title: "Empty Playlist",
                                message: "Add movies or series from any title page, or pick titles from your Watchlist.",
                                actionTitle: model.library.isEmpty ? nil : "Add from Watchlist",
                                actionIcon: model.library.isEmpty ? nil : "plus",
                                action: model.library.isEmpty ? nil : { showingAddTitles = true }
                            )
                            .padding(.top, 12)
                        }
                        .padding(PolarSpacing.md)
                    }
                } else if viewMode == .grid {
                    ScrollView {
                        VStack(alignment: .leading, spacing: PolarSpacing.md) {
                            headerCard(playlist)
                            if let errorMessage {
                                errorBanner(errorMessage)
                            }
                            if kindFilter != .all {
                                activeKindChip
                            }
                            if items.isEmpty {
                                emptyFilterState
                            } else {
                                LazyVGrid(columns: gridColumns, spacing: 14) {
                                    ForEach(items, id: \.id) { entry in
                                        let card = entry.asCard
                                        TitleDrawerButton(card: card, imageURL: card.poster, cornerRadius: PolarRadii.card) {
                                            PosterCard(card: card, isSaved: model.isSaved(card.id))
                                        }
                                        .contextMenu {
                                            CardContextMenu(card: card, model: model)
                                            Button(role: .destructive) {
                                                removeEntries([entry], from: playlist.id)
                                            } label: {
                                                Label("Remove from Playlist", systemImage: "minus.circle")
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        .padding(PolarSpacing.md)
                    }
                } else {
                    List {
                        Section {
                            headerCard(playlist)
                                .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 8, trailing: 16))
                                .listRowBackground(Color.clear)
                                .listRowSeparator(.hidden)

                            if let errorMessage {
                                errorBanner(errorMessage)
                                    .listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 8, trailing: 16))
                                    .listRowBackground(Color.clear)
                                    .listRowSeparator(.hidden)
                            }

                            if kindFilter != .all {
                                activeKindChip
                                    .listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 8, trailing: 16))
                                    .listRowBackground(Color.clear)
                                    .listRowSeparator(.hidden)
                            }
                        }

                        if items.isEmpty {
                            Section {
                                emptyFilterState
                                    .listRowBackground(Color.clear)
                                    .listRowSeparator(.hidden)
                            }
                        } else {
                            Section {
                                ForEach(items, id: \.id) { entry in
                                    playlistListRow(entry, playlistId: playlist.id)
                                        .listRowBackground(PolarColors.canvas)
                                }
                                .onDelete { offsets in
                                    let toRemove = offsets.map { items[$0] }
                                    removeEntries(toRemove, from: playlist.id)
                                }
                                .onMove(perform: isFiltered ? nil : { source, destination in
                                    guard let from = source.first else { return }
                                    let to = destination > from ? destination - 1 : destination
                                    do {
                                        try model.movePlaylistItem(playlistId: playlist.id, from: from, to: to)
                                        errorMessage = nil
                                        feedbackCount += 1
                                    } catch {
                                        errorMessage = error.localizedDescription
                                    }
                                })
                            }
                        }
                    }
                    .listStyle(.plain)
                    .scrollContentBackground(.hidden)
                }
            } else {
                PolarEmptyState(
                    icon: "trash",
                    title: "Playlist Deleted",
                    message: "This playlist is no longer available."
                )
            }
        }
        .searchable(
            text: $searchQuery,
            placement: .navigationBarDrawer(displayMode: .automatic),
            prompt: "Search in \(playlist?.name ?? "Playlist")"
        )
        .scrollDismissesKeyboard(.interactively)
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(playlist?.name ?? "Playlist")
        .navigationBarTitleDisplayMode(.inline)
        .sensoryFeedback(.selection, trigger: feedbackCount)
        .toolbar {
            if let playlist, !playlist.items.isEmpty, viewMode == .list, !isFiltered {
                ToolbarItem(placement: .topBarTrailing) {
                    EditButton()
                        .foregroundStyle(PolarColors.ink)
                }
            }

            if let playlist {
                let hasMixedKinds = playlist.items.contains { $0.kind == "movie" }
                    && playlist.items.contains { $0.kind == "series" }
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        if !playlist.items.isEmpty {
                            Button {
                                let next: DisplayMode = viewMode == .list ? .grid : .list
                                if reduceMotion {
                                    viewMode = next
                                } else {
                                    withAnimation(PolarMotion.quick) { viewMode = next }
                                }
                                feedbackCount += 1
                            } label: {
                                Label(
                                    viewMode == .list ? "View as Grid" : "View as List",
                                    systemImage: viewMode == .list ? "square.grid.2x2" : "list.bullet"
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
                        if !model.library.isEmpty {
                            Divider()
                            Button {
                                showingAddTitles = true
                            } label: {
                                Label("Add from Watchlist", systemImage: "plus.circle")
                            }
                        }
                        Button {
                            renameText = playlist.name
                            showingRename = true
                        } label: {
                            Label("Rename Playlist", systemImage: "pencil")
                        }
                        if !playlist.items.isEmpty {
                            ShareLink(item: shareText(for: playlist)) {
                                Label("Share List", systemImage: "square.and.arrow.up")
                            }
                        }
                        Divider()
                        Button(role: .destructive) {
                            confirmingDelete = true
                        } label: {
                            Label("Delete Playlist", systemImage: "trash")
                        }
                    } label: {
                        Image(systemName: "ellipsis.circle")
                            .foregroundStyle(PolarColors.ink)
                    }
                    .accessibilityLabel("Playlist Options")
                }
            }
        }
        .alert("Rename Playlist", isPresented: $showingRename) {
            TextField("Playlist Name", text: $renameText)
            Button("Save") {
                let trimmed = String(renameText.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
                guard !trimmed.isEmpty else { return }
                do {
                    try model.renamePlaylist(id: playlistId, name: trimmed)
                    errorMessage = nil
                } catch {
                    errorMessage = error.localizedDescription
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Choose a new name (up to 60 characters).")
        }
        .confirmationDialog(
            "Delete \"\(playlist?.name ?? "Playlist")\"?",
            isPresented: $confirmingDelete,
            titleVisibility: .visible
        ) {
            Button("Delete Playlist", role: .destructive) {
                do {
                    try model.deletePlaylist(id: playlistId)
                    dismiss()
                } catch {
                    errorMessage = error.localizedDescription
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Deleting a playlist doesn't remove its titles from your Watchlist or History.")
        }
        .sheet(isPresented: $showingAddTitles) {
            if let playlist {
                AddFromWatchlistSheet(playlistId: playlist.id, playlistName: playlist.name, model: model)
                    .polarityPreferences(model.settings)
                    .preferredColorScheme(model.settings.resolvedColorScheme)
                    .tint(PolarColors.ink)
            }
        }
    }

    private func headerCard(_ playlist: PlaylistRecord) -> some View {
        HStack(spacing: 14) {
            PlaylistCoverCollage(items: playlist.items, size: 74, cornerRadius: 12)
            VStack(alignment: .leading, spacing: 4) {
                Text(playlist.name)
                    .font(.polar(.title3, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(2)
                Text(playlistSummaryText(playlist.items))
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .monospacedDigit()
            }
            Spacer(minLength: 0)
        }
        .padding(14)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
    }

    private var activeKindChip: some View {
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

    private func playlistListRow(_ entry: PlaylistEntry, playlistId: String) -> some View {
        let card = entry.asCard
        return TitleDrawerButton(card: card, imageURL: card.poster, cornerRadius: 6) {
            HStack(spacing: 12) {
                PolarImage(url: entry.poster, maxPixelSize: 200)
                    .frame(width: 46, height: 69)
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                    )
                    .drawerArt(cornerRadius: 6)

                VStack(alignment: .leading, spacing: 4) {
                    Text(entry.name ?? entry.id)
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(2)
                    HStack(spacing: 6) {
                        Text(entry.kind == "series" ? "Series" : "Movie")
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkSecondary)
                        if model.isSaved(entry.id) {
                            Image(systemName: "bookmark.fill")
                                .font(.polar(10))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .accessibilityLabel("In Watchlist")
                        }
                    }
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.right")
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            .contentShape(Rectangle())
        }
        .contextMenu {
            CardContextMenu(card: card, model: model)
            Button(role: .destructive) {
                removeEntries([entry], from: playlistId)
            } label: {
                Label("Remove from Playlist", systemImage: "minus.circle")
            }
        }
    }

    private var emptyFilterState: some View {
        PolarEmptyState(
            icon: "line.3.horizontal.decrease.circle",
            title: "No Matching Titles",
            message: "Try a different search or filter.",
            compact: true,
            actionTitle: "Clear Filters"
        ) {
            searchQuery = ""
            kindFilter = .all
        }
        .padding(.top, 12)
    }

    private func errorBanner(_ message: String) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.red)
            Text(message)
                .font(.polar(.caption))
                .foregroundStyle(.red)
            Spacer()
            Button {
                errorMessage = nil
            } label: {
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

    private func removeEntries(_ entries: [PlaylistEntry], from playlistId: String) {
        do {
            for entry in entries {
                try model.togglePlaylistMembership(playlistId: playlistId, card: entry.asCard)
            }
            errorMessage = nil
            feedbackCount += 1
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}

/// Quick picker allowing users to add or remove titles from their Watchlist directly into a playlist.
private struct AddFromWatchlistSheet: View {
    let playlistId: String
    let playlistName: String
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var query = ""
    @State private var errorMessage: String?
    @State private var feedbackCount = 0

    private var memberIDs: Set<String> {
        let items = model.playlists.first(where: { $0.id == playlistId })?.items ?? []
        return Set(items.map(\.id))
    }

    private var filteredLibrary: [SavedTitle] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !trimmed.isEmpty else { return model.library }
        return model.library.filter { $0.name.lowercased().contains(trimmed) }
    }

    var body: some View {
        NavigationStack {
            List {
                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(.red)
                    }
                }

                if filteredLibrary.isEmpty {
                    PolarEmptyState(
                        icon: "bookmark",
                        title: query.isEmpty ? "Watchlist Is Empty" : "No Matching Titles",
                        message: query.isEmpty ? "Save movies and series to your Watchlist first." : "Try another search term.",
                        compact: true
                    )
                    .listRowBackground(Color.clear)
                } else {
                    ForEach(filteredLibrary, id: \.id) { saved in
                        let included = memberIDs.contains(saved.id)
                        Button {
                            do {
                                try model.togglePlaylistMembership(playlistId: playlistId, card: saved.asCard)
                                errorMessage = nil
                                feedbackCount += 1
                            } catch {
                                errorMessage = error.localizedDescription
                            }
                        } label: {
                            HStack(spacing: 12) {
                                PolarImage(url: saved.poster, maxPixelSize: 160)
                                    .frame(width: 36, height: 54)
                                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(saved.name)
                                        .font(.polar(.subheadline, weight: .semibold))
                                        .foregroundStyle(PolarColors.ink)
                                        .lineLimit(1)
                                    Text(saved.kind == "series" ? "Series" : "Movie")
                                        .font(.polar(.caption))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                                Spacer()
                                Image(systemName: included ? "checkmark.circle.fill" : "plus.circle")
                                    .font(.polar(.title3))
                                    .foregroundStyle(included ? PolarColors.ink : PolarColors.inkSecondary)
                            }
                        }
                        .polarGroupedRow()
                        .accessibilityAddTraits(included ? .isSelected : [])
                    }
                }
            }
            .listStyle(.insetGrouped)
            .polarGroupedList()
            .scrollDismissesKeyboard(.interactively)
            .searchable(text: $query, prompt: "Search Watchlist")
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .navigationTitle("Add to \(playlistName)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
    }
}

/// Checklist sheet to add/remove a `Card` across all playlists or create a new playlist inline.
struct PlaylistPickerSheet: View {
    let card: Card
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var newPlaylistName = ""
    @State private var errorMessage: String?
    @State private var feedbackCount = 0

    private static let maxPlaylists = 100

    private var trimmedNewName: String {
        String(newPlaylistName.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: 12) {
                        PolarImage(url: card.poster ?? card.background, maxPixelSize: 160)
                            .frame(width: 40, height: 60)
                            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                        VStack(alignment: .leading, spacing: 2) {
                            Text(card.name)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(2)
                            Text(card.kind == "series" ? "Series" : "Movie")
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }
                }
                .polarGroupedRow()

                Section {
                    HStack {
                        TextField("Create playlist…", text: $newPlaylistName)
                            .submitLabel(.done)
                            .onSubmit(createNewPlaylist)
                            .disabled(model.playlists.count >= Self.maxPlaylists)
                        Button("Create", action: createNewPlaylist)
                            .fontWeight(.semibold)
                            .foregroundStyle(PolarColors.ink)
                            .disabled(trimmedNewName.isEmpty || model.playlists.count >= Self.maxPlaylists)
                    }
                    if model.playlists.count >= Self.maxPlaylists {
                        Text("You've reached the maximum of \(Self.maxPlaylists) playlists.")
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                    if let errorMessage {
                        Text(errorMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(.red)
                    }
                } header: {
                    Text("New Playlist")
                }
                .polarGroupedRow()

                Section("Your Playlists") {
                    if model.playlists.isEmpty {
                        Text("No playlists yet — create one above.")
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(model.playlists, id: \.id) { list in
                            let included = list.items.contains(where: { $0.id == card.id })
                            Button {
                                do {
                                    try model.togglePlaylistMembership(playlistId: list.id, card: card)
                                    errorMessage = nil
                                    feedbackCount += 1
                                } catch {
                                    errorMessage = error.localizedDescription
                                }
                            } label: {
                                HStack(spacing: 12) {
                                    PlaylistCoverCollage(items: list.items, size: 42, cornerRadius: 8)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(list.name)
                                            .font(.polar(.subheadline, weight: .medium))
                                            .foregroundStyle(PolarColors.ink)
                                            .lineLimit(1)
                                        Text(playlistSummaryText(list.items))
                                            .font(.polar(.caption))
                                            .foregroundStyle(PolarColors.inkSecondary)
                                            .monospacedDigit()
                                    }
                                    Spacer()
                                    Image(systemName: included ? "checkmark.circle.fill" : "circle")
                                        .font(.polar(.title3))
                                        .foregroundStyle(included ? PolarColors.ink : PolarColors.inkSecondary)
                                }
                            }
                            .accessibilityLabel("\(list.name), \(playlistSummaryText(list.items))")
                            .accessibilityAddTraits(included ? .isSelected : [])
                        }
                    }
                }
                .polarGroupedRow()
            }
            .listStyle(.insetGrouped)
            .polarGroupedList()
            .scrollDismissesKeyboard(.interactively)
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .navigationTitle("Add to Playlist")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
    }

    private func createNewPlaylist() {
        let name = trimmedNewName
        guard !name.isEmpty, model.playlists.count < Self.maxPlaylists else { return }
        do {
            _ = try model.createPlaylist(name: name, firstCard: card)
            newPlaylistName = ""
            errorMessage = nil
            feedbackCount += 1
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
