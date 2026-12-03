import Foundation
import PolarKit
import Testing

@Suite("Phase 5 — Anime Hub, Full Library, Offline Downloads & Local Files")
struct Phase5ContentTests {
    private func makeClient() throws -> (PolarClient, URL) {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-phase5-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let paths = ClientPaths(
            dataDir: dir.path,
            cacheDir: dir.appendingPathComponent("cache").path,
            downloadsDir: dir.appendingPathComponent("downloads").path
        )
        let client = try PolarClient(paths: paths, secrets: InMemoryKeychainStore(), events: nil)
        return (client, dir)
    }

    @Test("Anime franchise distinct season labels come from Rust crates/anime")
    func animeDistinctSeasonLabelsMatchDesktop() {
        let labels = animeDistinctSeasonLabels(
            titles: [
                ["Tower of Glass"],
                ["Tower of Glass Season 2"],
                ["Tower of Glass: Endless Keep"],
                ["Tower of Glass: Endless Keep - The Parting"],
                ["Unrelated Spin-Off"],
            ],
            fallbacks: ["Season 1", "Season 2", "Season 3", "Season 4", "Season 5"]
        )
        #expect(labels == ["Season 1", "Season 2", "Endless Keep", "The Parting", "Unrelated Spin-Off"])
    }

    @Test("Playlists support create, checklist toggle, reorder, rename, and delete via Rust")
    @MainActor
    func playlistsLifecycle() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.p5.\(UUID().uuidString)")!)
        let bbb = Card(id: "tt0000100", kind: "movie", name: "Big Buck Bunny", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)
        let sintel = Card(id: "tt0000105", kind: "movie", name: "Sintel", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)

        let created = try model.createPlaylist(name: "Open Films", firstCard: bbb)
        try model.togglePlaylistMembership(playlistId: created.id, card: sintel)
        #expect(model.playlists.first?.items.map(\.id) == ["tt0000100", "tt0000105"])

        try model.movePlaylistItem(playlistId: created.id, from: 1, to: 0)
        #expect(model.playlists.first?.items.map(\.id) == ["tt0000105", "tt0000100"])

        try model.renamePlaylist(id: created.id, name: "Blender Classics")
        #expect(model.playlists.first?.name == "Blender Classics")

        try model.deletePlaylist(id: created.id)
        #expect(model.playlists.isEmpty)
    }

    @Test("Downloads directory is marked excluded from iCloud backup (App Store Guideline 2.23)")
    func downloadsFolderExcludedFromBackup() throws {
        let paths = try PolarClient.defaultPaths()
        let downloadsURL = URL(fileURLWithPath: paths.downloadsDir, isDirectory: true)
        let values = try downloadsURL.resourceValues(forKeys: [.isExcludedFromBackupKey])
        #expect(values.isExcludedFromBackup == true)
    }

    @Test("LocalFilesManager imports, persists bookmarks, and resolves playable local MKV files")
    @MainActor
    func localFilesBookmarkPersistence() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-localfiles-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let sampleFile = dir.appendingPathComponent("BigBuckBunny.mkv")
        try Data([0x1A, 0x45, 0xDF, 0xA3, 0x01, 0x02, 0x03, 0x04]).write(to: sampleFile)

        let suiteName = "polarity.localfiles.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        let manager = LocalFilesManager(defaults: defaults)
        let added = manager.importURLs([sampleFile])
        #expect(added.count == 1)
        #expect(added[0].name == "BigBuckBunny")
        #expect(added[0].fileSize == 8)

        // Reload in a fresh manager instance to verify bookmark persistence.
        let reloaded = LocalFilesManager(defaults: defaults)
        #expect(reloaded.files.count == 1)
        let resolved = reloaded.resolvePlayableURL(for: reloaded.files[0])
        #expect(resolved != nil)
        if let resolved {
            defer { resolved.stopAccess() }
            let playback = reloaded.files[0].asPlaybackRequest(resolvedURL: resolved.url)
            #expect(playback.source.url.hasPrefix("file://"))
            #expect(playback.card.name == "BigBuckBunny")
        }
    }

    @Test("Mark watched and mark unwatched update watch history cleanly")
    @MainActor
    func watchedAndUnwatchedState() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.watched.\(UUID().uuidString)")!)
        let item = Resume(
            metaId: "tt0000100",
            videoId: "tt0000100",
            kind: "movie",
            name: "Big Buck Bunny",
            poster: nil,
            background: nil,
            season: nil,
            episode: nil,
            episodeTitle: nil,
            position: 100,
            duration: 600,
            streamJson: "",
            updatedAt: 0
        )
        model.markWatched(resume: item)
        #expect(model.watchHistory.contains(where: { $0.videoId == "tt0000100" }))

        model.markUnwatched(videoId: "tt0000100")
        #expect(!model.watchHistory.contains(where: { $0.videoId == "tt0000100" }))
    }
}
