import PolarKit
import SwiftUI

/// Displays a single playlist with native drag-to-reorder, swipe-to-remove, rename, and delete.
struct PlaylistDetailView: View {
    let playlistId: String
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var showingRename = false
    @State private var renameText = ""
    @State private var confirmingDelete = false

    private var playlist: PlaylistRecord? {
        model.playlists.first { $0.id == playlistId }
    }

    var body: some View {
        Group {
            if let playlist {
                if playlist.items.isEmpty {
                    ContentUnavailableView(
                        "Empty Playlist",
                        systemImage: "music.note.list",
                        description: Text("Add movies or series from any title page using the playlist button.")
                    )
                } else {
                    List {
                        ForEach(playlist.items, id: \.id) { entry in
                            NavigationLink(value: entry.asCard) {
                                HStack(spacing: 12) {
                                    PolarImage(url: entry.poster, maxPixelSize: 200)
                                        .frame(width: 44, height: 66)
                                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                    VStack(alignment: .leading, spacing: 3) {
                                        Text(entry.name ?? entry.id)
                                            .font(.polar(.subheadline, weight: .semibold))
                                            .lineLimit(2)
                                        Text(entry.kind == "series" ? "Series" : "Movie")
                                            .font(.polar(.caption))
                                            .foregroundStyle(.secondary)
                                    }
                                }
                            }
                        }
                        .onDelete { offsets in
                            for index in offsets {
                                let item = playlist.items[index]
                                try? model.togglePlaylistMembership(playlistId: playlist.id, card: item.asCard)
                            }
                        }
                        .onMove { source, destination in
                            guard let from = source.first else { return }
                            let to = destination > from ? destination - 1 : destination
                            try? model.movePlaylistItem(playlistId: playlist.id, from: from, to: to)
                        }
                    }
                    .listStyle(.plain)
                }
            } else {
                ContentUnavailableView("Playlist Deleted", systemImage: "trash")
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(playlist?.name ?? "Playlist")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                EditButton()
            }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button {
                        renameText = playlist?.name ?? ""
                        showingRename = true
                    } label: {
                        Label("Rename", systemImage: "pencil")
                    }
                    Button(role: .destructive) {
                        confirmingDelete = true
                    } label: {
                        Label("Delete Playlist", systemImage: "trash")
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
            }
        }
        .alert("Rename Playlist", isPresented: $showingRename) {
            TextField("Playlist Name", text: $renameText)
            Button("Save") {
                try? model.renamePlaylist(id: playlistId, name: renameText)
            }
            Button("Cancel", role: .cancel) {}
        }
        .confirmationDialog("Delete Playlist?", isPresented: $confirmingDelete, titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                try? model.deletePlaylist(id: playlistId)
                dismiss()
            }
            Button("Cancel", role: .cancel) {}
        }
    }
}

/// Checklist sheet to add/remove a `Card` across all playlists or create a new playlist inline.
struct PlaylistPickerSheet: View {
    let card: Card
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var newPlaylistName = ""
    @State private var errorMessage: String?

    var body: some View {
        NavigationStack {
            List {
                Section("New Playlist") {
                    HStack {
                        TextField("Create playlist…", text: $newPlaylistName)
                        Button("Create") {
                            let trimmed = newPlaylistName.trimmingCharacters(in: .whitespacesAndNewlines)
                            guard !trimmed.isEmpty else { return }
                            do {
                                _ = try model.createPlaylist(name: trimmed, firstCard: card)
                                newPlaylistName = ""
                                errorMessage = nil
                            } catch {
                                errorMessage = error.localizedDescription
                            }
                        }
                        .fontWeight(.semibold)
                        .disabled(newPlaylistName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                    if let errorMessage {
                        Text(errorMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(.red)
                    }
                }

                Section("Your Playlists") {
                    if model.playlists.isEmpty {
                        Text("No playlists yet.")
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(model.playlists, id: \.id) { list in
                            let included = list.items.contains(where: { $0.id == card.id })
                            Button {
                                try? model.togglePlaylistMembership(playlistId: list.id, card: card)
                            } label: {
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(list.name)
                                            .foregroundStyle(.primary)
                                        Text("\(list.items.count) title\(list.items.count == 1 ? "" : "s")")
                                            .font(.polar(.caption))
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Image(systemName: included ? "checkmark.circle.fill" : "circle")
                                        .foregroundStyle(included ? PolarColors.accent : .secondary)
                                }
                            }
                        }
                    }
                }
            }
            .listStyle(.insetGrouped)
            .navigationTitle("Add to Playlist")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}
