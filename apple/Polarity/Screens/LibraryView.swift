import PolarKit
import SwiftUI

/// Full Library screen with Saved, Watching, History, Playlists, Offline Downloads, Local Files,
/// and Calendar access.
struct LibraryView: View {
    @Bindable var model: AppModel
    @State private var section: LibrarySection = .saved
    @State private var sectionEdge: Edge = .trailing
    @Namespace private var sectionPill
    @Environment(\.motionReduced) private var reduceMotion
    @State private var showingNewPlaylist = false
    @State private var newPlaylistName = ""
    @State private var showingFileImporter = false
    @State private var activePlayback: PlaybackSessionRequest?
    @State private var activeSecurityStop: (() -> Void)?
    @State private var localFileError: String?

    enum LibrarySection: String, CaseIterable, Identifiable {
        case saved = "Saved"
        case watching = "Watching"
        case history = "History"
        case playlists = "Playlists"
        case downloads = "Downloads"
        case localFiles = "Local Files"

        var id: String { rawValue }
    }

    @Environment(\.polarCardStyle) private var cardStyle
    /// Poster columns sized by Settings → Appearance → Card Size.
    private var columns: [GridItem] {
        let min = cardStyle.posterWidth - 2
        return [GridItem(.adaptive(minimum: min, maximum: min * 1.5), spacing: 12)]
    }

    var body: some View {
        libraryBody
            .onChange(of: model.pendingLibrarySection, initial: true) { _, next in
                guard let next, let wanted = LibrarySection(rawValue: next) else { return }
                section = wanted
                model.pendingLibrarySection = nil
            }
    }

    private var libraryBody: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: PolarSpacing.sm) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(LibrarySection.allCases) { sec in
                            Button {
                                guard sec != section else { return }
                                sectionEdge = PolarMotion.edge(from: section, to: sec, in: LibrarySection.allCases)
                                withAnimation(PolarMotion.snappy) { section = sec }
                            } label: {
                                Text(sec.rawValue)
                                    .font(.polar(.subheadline, weight: .semibold))
                                    .foregroundStyle(section == sec ? PolarColors.pillInk : PolarColors.inkSecondary)
                                    .padding(.horizontal, 14)
                                    .padding(.vertical, 8)
                                    .background {
                                        // The light pill slides to the section chosen.
                                        Capsule().fill(PolarColors.surfaceElevated)
                                        if section == sec {
                                            Capsule()
                                                .fill(PolarColors.pillLight)
                                                .matchedGeometryEffect(id: "section", in: sectionPill)
                                        }
                                    }
                            }
                            .polarPressable()
                        }
                    }
                    .padding(.horizontal, PolarSpacing.md)
                    .padding(.vertical, PolarSpacing.xs)
                }

                ZStack(alignment: .topLeading) {
                    sectionContent
                        .id(section)
                        .transition(.polarSwap(from: sectionEdge, reduced: reduceMotion))
                }
                .frame(maxWidth: .infinity, alignment: .topLeading)
            }
        }
        .sensoryFeedback(.selection, trigger: section)
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Library")
        .navigationBarTitleDisplayMode(.large)
        .toolbar {
            if model.settings.showCalendar {
                ToolbarItem(placement: .topBarTrailing) {
                    NavigationLink(destination: CalendarView(model: model)) {
                        Image(systemName: "calendar")
                    }
                    .accessibilityLabel("Release Calendar")
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    model.showingSettings = true
                } label: {
                    Image(systemName: "gearshape")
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
                let trimmed = newPlaylistName.trimmingCharacters(in: .whitespacesAndNewlines)
                if !trimmed.isEmpty {
                    _ = try? model.createPlaylist(name: trimmed)
                }
                newPlaylistName = ""
            }
            Button("Cancel", role: .cancel) { newPlaylistName = "" }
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

    // MARK: - Saved / Watching / History

    @ViewBuilder
    private var sectionContent: some View {
        switch section {
        case .saved:
            savedContent
        case .watching:
            resumeContent(
                model.continueWatching,
                emptyTitle: "Nothing In Progress",
                emptyMessage: "Titles you start watching will appear here."
            )
        case .history:
            resumeContent(
                model.watchHistory,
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

    @ViewBuilder
    private var savedContent: some View {
        if model.library.isEmpty {
            ContentUnavailableView(
                "Your Watchlist Is Empty",
                systemImage: "bookmark",
                description: Text("Save movies and series from Home, Discover, or Search to find them here.")
            )
            .padding(.top, 64)
        } else {
            LazyVGrid(columns: columns, spacing: 14) {
                ForEach(model.library, id: \.id) { saved in
                    let card = saved.asCard
                    TitleDrawerButton(card: card, imageURL: card.poster ?? card.background, cornerRadius: 8) {
                        PosterCard(card: card, isSaved: true)
                    }
                    .contextMenu {
                        CardContextMenu(card: card, model: model)
                    }
                }
            }
            .padding(PolarSpacing.md)
        }
    }

    @ViewBuilder
    private func resumeContent(_ items: [Resume], emptyTitle: String, emptyMessage: String) -> some View {
        if items.isEmpty {
            ContentUnavailableView(
                emptyTitle,
                systemImage: "clock.arrow.circlepath",
                description: Text(emptyMessage)
            )
            .padding(.top, 64)
        } else {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 220, maximum: 340), spacing: 12)], spacing: 14) {
                ForEach(items, id: \.videoId) { item in
                    TitleDrawerButton(card: item.asCard, imageURL: item.background ?? item.poster, cornerRadius: PolarRadii.card) {
                        LandscapeCard(
                            title: item.name,
                            subtitle: item.episodeSubtitle,
                            imageURL: item.background ?? item.poster,
                            progress: item.progressFraction
                        )
                    }
                    .contextMenu {
                        Button(role: .destructive) {
                            model.markUnwatched(videoId: item.videoId)
                        } label: {
                            Label("Mark as Unwatched", systemImage: "eye.slash")
                        }
                    }
                }
            }
            .padding(PolarSpacing.md)
        }
    }

    // MARK: - Playlists

    private var playlistsContent: some View {
        VStack(alignment: .leading, spacing: PolarSpacing.md) {
            HStack {
                Text("\(model.playlists.count) Playlist\(model.playlists.count == 1 ? "" : "s")")
                    .font(.polar(.subheadline, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
                Spacer()
                Button {
                    showingNewPlaylist = true
                } label: {
                    Label("New Playlist", systemImage: "plus")
                        .font(.polar(.subheadline, weight: .semibold))
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            }
            .padding(.horizontal, PolarSpacing.md)
            .padding(.top, PolarSpacing.sm)

            if model.playlists.isEmpty {
                ContentUnavailableView(
                    "No Playlists Yet",
                    systemImage: "text.badge.plus",
                    description: Text("Create curated lists of movies and series — synced across your signed-in devices.")
                )
                .padding(.top, 40)
            } else {
                LazyVStack(spacing: 10) {
                    ForEach(model.playlists, id: \.id) { playlist in
                        NavigationLink(value: playlist) {
                            HStack(spacing: 12) {
                                ZStack {
                                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                                        .fill(PolarColors.surfaceElevated)
                                        .frame(width: 56, height: 56)
                                    if let poster = playlist.items.first?.poster {
                                        PolarImage(url: poster, maxPixelSize: 180)
                                            .frame(width: 56, height: 56)
                                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                                    } else {
                                        Image(systemName: "film.stack")
                                            .foregroundStyle(PolarColors.inkSecondary)
                                    }
                                }
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(playlist.name)
                                        .font(.polar(.headline))
                                        .foregroundStyle(PolarColors.ink)
                                    Text("\(playlist.items.count) title\(playlist.items.count == 1 ? "" : "s")")
                                        .font(.polar(.caption))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                                Spacer()
                                Image(systemName: "chevron.right")
                                    .font(.polar(.caption, weight: .semibold))
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                            .padding(12)
                            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                        }
                        .buttonStyle(.plain)
                        .contextMenu {
                            Button(role: .destructive) {
                                try? model.deletePlaylist(id: playlist.id)
                            } label: {
                                Label("Delete Playlist", systemImage: "trash")
                            }
                        }
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }
        .padding(.bottom, PolarSpacing.xl)
    }

    // MARK: - Offline Downloads

    private var downloadsContent: some View {
        VStack(alignment: .leading, spacing: PolarSpacing.md) {
            if let storage = model.downloadsStorage {
                HStack(spacing: 12) {
                    Image(systemName: "internaldrive")
                        .font(.polar(.title3))
                        .foregroundStyle(PolarColors.accent)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(ByteCountFormatter.string(fromByteCount: Int64(storage.usedBytes), countStyle: .file))
                            .font(.polar(.headline))
                            .foregroundStyle(PolarColors.ink)
                        Text("\(storage.completedCount) ready offline · \(storage.activeCount) downloading · Excluded from iCloud backup")
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                    Spacer()
                }
                .padding(14)
                .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                .padding(.horizontal, PolarSpacing.md)
                .padding(.top, PolarSpacing.sm)
            }

            if model.downloads.isEmpty {
                ContentUnavailableView(
                    "No Offline Downloads",
                    systemImage: "arrow.down.circle",
                    description: Text("Download movies or episodes from any title's Sources sheet to watch offline in Airplane Mode.")
                )
                .padding(.top, 40)
            } else {
                LazyVStack(spacing: 10) {
                    ForEach(model.downloads, id: \.id) { dl in
                        downloadRow(dl)
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }
        .padding(.bottom, PolarSpacing.xl)
    }

    private func downloadRow(_ dl: OfflineDownload) -> some View {
        HStack(spacing: 12) {
            PolarImage(url: dl.background ?? dl.poster, maxPixelSize: 260)
                .frame(width: 84, height: 52)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

            VStack(alignment: .leading, spacing: 4) {
                Text(dl.name)
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                if let ep = dl.episodeSubtitle {
                    Text(ep)
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                }

                switch dl.state {
                case .downloading:
                    ProgressView(value: dl.progressFraction)
                        .tint(PolarColors.accent)
                    Text(downloadBytesText(dl))
                        .font(.polar(.caption2).monospacedDigit())
                        .foregroundStyle(PolarColors.inkTertiary)
                case .paused:
                    Text("Paused · \(downloadBytesText(dl))")
                        .font(.polar(.caption2))
                        .foregroundStyle(.orange)
                case .done:
                    Text("Ready Offline · \(ByteCountFormatter.string(fromByteCount: Int64(dl.received), countStyle: .file))")
                        .font(.polar(.caption2))
                        .foregroundStyle(.green)
                case .failed:
                    Text(dl.error ?? "Download failed")
                        .font(.polar(.caption2))
                        .foregroundStyle(.red)
                        .lineLimit(2)
                }
            }

            Spacer(minLength: 4)

            switch dl.state {
            case .done:
                Button {
                    activePlayback = dl.asPlaybackRequest(resumeAt: 0)
                } label: {
                    Image(systemName: "play.circle.fill")
                        .font(.polar(.title2))
                        .foregroundStyle(PolarColors.accent)
                }
                .buttonStyle(.plain)
            case .downloading:
                Button {
                    model.pauseDownload(id: dl.id)
                } label: {
                    Image(systemName: "pause.circle")
                        .font(.polar(.title2))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                .buttonStyle(.plain)
            case .paused, .failed:
                Button {
                    model.resumeDownload(id: dl.id)
                } label: {
                    Image(systemName: "arrow.clockwise.circle")
                        .font(.polar(.title2))
                        .foregroundStyle(PolarColors.accent)
                }
                .buttonStyle(.plain)
            }
        }
        .padding(12)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .contextMenu {
            if dl.state == .done {
                Button {
                    activePlayback = dl.asPlaybackRequest(resumeAt: 0)
                } label: {
                    Label("Play Offline", systemImage: "play.fill")
                }
            }
            Button(role: .destructive) {
                model.deleteDownload(id: dl.id)
            } label: {
                Label("Delete Download", systemImage: "trash")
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

    // MARK: - Local Files

    private var localFilesContent: some View {
        VStack(alignment: .leading, spacing: PolarSpacing.md) {
            HStack {
                Text("Play MKV, MP4, MOV & more from Files")
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                Spacer()
                Button {
                    showingFileImporter = true
                } label: {
                    Label("Import", systemImage: "folder.badge.plus")
                        .font(.polar(.subheadline, weight: .semibold))
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            }
            .padding(.horizontal, PolarSpacing.md)
            .padding(.top, PolarSpacing.sm)

            if let localFileError {
                Text(localFileError)
                    .font(.polar(.caption))
                    .foregroundStyle(.red)
                    .padding(.horizontal, PolarSpacing.md)
            }

            if model.localFiles.files.isEmpty {
                ContentUnavailableView(
                    "No Local Files Added",
                    systemImage: "doc.badge.plus",
                    description: Text("Pick any video file from the iOS Files app or external storage to play directly in PolarPlayer.")
                )
                .padding(.top, 40)
            } else {
                LazyVStack(spacing: 10) {
                    ForEach(model.localFiles.files) { file in
                        Button {
                            if let resolved = model.localFiles.resolvePlayableURL(for: file) {
                                activeSecurityStop = resolved.stopAccess
                                activePlayback = file.asPlaybackRequest(resolvedURL: resolved.url)
                            } else {
                                localFileError = "Couldn't access \"\(file.name)\". Re-import it from Files."
                            }
                        } label: {
                            HStack(spacing: 12) {
                                Image(systemName: "film")
                                    .font(.polar(.title3))
                                    .foregroundStyle(PolarColors.accent)
                                    .frame(width: 44, height: 44)
                                    .background(PolarColors.surfaceElevated, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(file.name)
                                        .font(.polar(.subheadline, weight: .semibold))
                                        .foregroundStyle(PolarColors.ink)
                                        .lineLimit(1)
                                    if let size = file.fileSize {
                                        Text(ByteCountFormatter.string(fromByteCount: size, countStyle: .file))
                                            .font(.polar(.caption))
                                            .foregroundStyle(PolarColors.inkSecondary)
                                    }
                                }
                                Spacer()
                                Image(systemName: "play.fill")
                                    .foregroundStyle(PolarColors.accent)
                            }
                            .padding(12)
                            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                        }
                        .buttonStyle(.plain)
                        .contextMenu {
                            Button(role: .destructive) {
                                model.localFiles.remove(id: file.id)
                            } label: {
                                Label("Remove from List", systemImage: "trash")
                            }
                        }
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }
        .padding(.bottom, PolarSpacing.xl)
    }
}
