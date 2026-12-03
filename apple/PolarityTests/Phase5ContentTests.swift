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

    @Test("LocalFilesManager deduplicates re-imports, removes entries, and handles missing files")
    @MainActor
    func localFilesDeduplicationRemovalAndMissingFile() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-localfiles-edge-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        #expect(!LocalFilesManager.supportedVideoTypes.isEmpty)

        let first = dir.appendingPathComponent("ElephantsDream.mp4")
        let second = dir.appendingPathComponent("TearsOfSteel.mkv")
        try Data(repeating: 0x01, count: 16).write(to: first)
        try Data(repeating: 0x02, count: 32).write(to: second)

        let suiteName = "polarity.localfiles.edge.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        let manager = LocalFilesManager(defaults: defaults)

        manager.importURLs([first])
        manager.importURLs([second])
        #expect(manager.files.count == 2)
        #expect(manager.files[0].name == "TearsOfSteel")

        // Re-importing the first file deduplicates and moves it to index 0.
        manager.importURLs([first])
        #expect(manager.files.count == 2)
        #expect(manager.files[0].name == "ElephantsDream")

        // Removing an entry persists across reloads.
        let removedId = manager.files[0].id
        manager.remove(id: removedId)
        #expect(manager.files.count == 1)

        let reloaded = LocalFilesManager(defaults: defaults)
        #expect(reloaded.files.count == 1)
        #expect(reloaded.files[0].name == "TearsOfSteel")

        // Fallback path resolution works when bookmarkData is empty, and fails cleanly once deleted.
        let fallbackEntry = LocalMediaFile(
            name: "TearsOfSteel",
            fileSize: 32,
            bookmarkData: Data(),
            fallbackPath: second.path
        )
        #expect(reloaded.resolvePlayableURL(for: fallbackEntry) != nil)
        try FileManager.default.removeItem(at: second)
        #expect(reloaded.resolvePlayableURL(for: fallbackEntry) == nil)

        // Corrupt persisted payload recovers to empty array.
        defaults.set(Data("corrupt-json".utf8), forKey: "polarity.localFiles.v1")
        let recovered = LocalFilesManager(defaults: defaults)
        #expect(recovered.files.isEmpty)
    }

    @Test("Playlists toggle membership add/remove and allow empty playlist creation")
    @MainActor
    func playlistToggleRemovalAndEmptyCreate() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.p5.pl.\(UUID().uuidString)")!)
        let empty = try model.createPlaylist(name: "Weekend Queue", firstCard: nil)
        #expect(empty.items.isEmpty)

        let tears = Card(id: "tt0000109", kind: "movie", name: "Tears of Steel", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)
        try model.togglePlaylistMembership(playlistId: empty.id, card: tears)
        #expect(model.playlists.first(where: { $0.id == empty.id })?.items.map(\.id) == ["tt0000109"])

        try model.togglePlaylistMembership(playlistId: empty.id, card: tears)
        #expect(model.playlists.first(where: { $0.id == empty.id })?.items.isEmpty == true)
    }

    @Test("LocalFilesManager supports rename, blank-name guard, and clearAll persistence")
    @MainActor
    func localFilesRenameAndClearAll() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-localfiles-rename-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let sample = dir.appendingPathComponent("Sintel.mkv")
        try Data(repeating: 0x05, count: 12).write(to: sample)

        let suite = "polarity.localfiles.rename.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        let manager = LocalFilesManager(defaults: defaults)
        let added = manager.importURLs([sample])
        let id = added[0].id

        manager.rename(id: id, to: "   ")
        #expect(manager.files[0].name == "Sintel")

        manager.rename(id: id, to: "Sintel (Director's Cut)")
        #expect(manager.files[0].name == "Sintel (Director's Cut)")

        let reloaded = LocalFilesManager(defaults: defaults)
        #expect(reloaded.files[0].name == "Sintel (Director's Cut)")

        reloaded.clearAll()
        #expect(reloaded.files.isEmpty)
        #expect(LocalFilesManager(defaults: defaults).files.isEmpty)
    }

    @Test("Library JSON export/import round-trips saved titles, progress, and playlists and removeFromContinueWatching works")
    @MainActor
    func libraryExportImportAndContinueWatchingRemoval() throws {
        let (clientA, dirA) = try makeClient()
        let (clientB, dirB) = try makeClient()
        defer {
            try? FileManager.default.removeItem(at: dirA)
            try? FileManager.default.removeItem(at: dirB)
        }

        let modelA = AppModel(client: clientA, defaults: UserDefaults(suiteName: "polarity.expA.\(UUID().uuidString)")!)
        let bbb = Card(id: "tt0000100", kind: "movie", name: "Big Buck Bunny", poster: nil, background: nil, logo: nil, releaseInfo: "2008", rating: nil)
        modelA.toggleLibrary(card: bbb)
        _ = try modelA.createPlaylist(name: "Open Shorts", firstCard: bbb)
        try clientA.saveProgress(resume: Resume(
            metaId: "tt0000100",
            videoId: "tt0000100",
            kind: "movie",
            name: "Big Buck Bunny",
            poster: nil,
            background: nil,
            season: nil,
            episode: nil,
            episodeTitle: nil,
            position: 150,
            duration: 600,
            streamJson: "",
            updatedAt: 1000
        ))
        modelA.reloadLocalState()
        #expect(modelA.continueWatching.count == 1)

        let exported = try modelA.exportLibraryJSON()
        #expect(exported.contains("tt0000100"))
        #expect(exported.contains("Open Shorts"))

        let modelB = AppModel(client: clientB, defaults: UserDefaults(suiteName: "polarity.expB.\(UUID().uuidString)")!)
        let summary = try modelB.importLibraryJSON(exported)
        #expect(summary.library >= 1)
        #expect(summary.progress >= 1)
        #expect(summary.playlists >= 1)
        #expect(modelB.isSaved("tt0000100"))
        #expect(modelB.playlists.contains(where: { $0.name == "Open Shorts" }))
        #expect(modelB.progressForVideo(metaId: "tt0000100", videoId: "tt0000100") == 150)

        modelB.removeFromContinueWatching(metaId: "tt0000100")
        #expect(!modelB.continueWatching.contains(where: { $0.metaId == "tt0000100" }))
    }
}
