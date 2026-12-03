import Foundation
import PolarKit
import Testing

private final class RecordingEventSink: ClientEventSink, @unchecked Sendable {
    private let lock = NSLock()
    private var received: [ClientEvent] = []

    func onEvent(event: ClientEvent) {
        lock.lock()
        received.append(event)
        lock.unlock()
    }

    var events: [ClientEvent] {
        lock.lock()
        defer { lock.unlock() }
        return received
    }
}

@Suite("Phase 1 PolarClient & Keychain Vault Tests")
struct PolarClientTests {
    private func makeTempPaths() -> (URL, ClientPaths) {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("polarity-client-test-\(UUID().uuidString)", isDirectory: true)
        let paths = ClientPaths(
            dataDir: root.appendingPathComponent("data", isDirectory: true).path,
            cacheDir: root.appendingPathComponent("cache", isDirectory: true).path,
            downloadsDir: root.appendingPathComponent("downloads", isDirectory: true).path
        )
        return (root, paths)
    }

    @Test("PolarClient exposes Home shelves, Discover catalogs, and genre resolution")
    func catalogDescriptorsAndGenres() throws {
        let (root, paths) = makeTempPaths()
        defer { try? FileManager.default.removeItem(at: root) }

        let client = try PolarClient(paths: paths, secrets: InMemoryKeychainStore(), events: nil)
        let shelves = client.homeShelves()
        #expect(shelves.count >= 17)
        #expect(client.discoverCatalogs(kind: "movie").contains { $0.id == "trending" })
        #expect(client.browseGenres(kind: "series").contains("Sci-Fi"))
        #expect(client.genreOf(query: "sci fi") == "Sci-Fi")
        #expect(client.genreOf(query: "docs") == "Documentary")
    }

    @Test("PolarClient persists library toggles, progress, play target, and events across reopen")
    func libraryProgressAndEventsPersist() throws {
        let (root, paths) = makeTempPaths()
        defer { try? FileManager.default.removeItem(at: root) }

        let keychain = InMemoryKeychainStore()
        let sink = RecordingEventSink()
        let client = try PolarClient(paths: paths, secrets: keychain, events: sink)

        let title = SavedTitle(
            id: "tt0000001",
            kind: "movie",
            name: "Big Buck Bunny",
            poster: nil,
            addedAt: 0
        )
        #expect(try client.toggleLibrary(item: title) == true)
        #expect(client.inLibrary(id: "tt0000001") == true)
        #expect(client.library().count == 1)

        let resume = Resume(
            metaId: "tt0000001",
            videoId: "tt0000001",
            kind: "movie",
            name: "Big Buck Bunny",
            poster: nil,
            background: nil,
            season: nil,
            episode: nil,
            episodeTitle: nil,
            position: 210.0,
            duration: 600.0,
            streamJson: "",
            updatedAt: 0
        )
        try client.saveProgress(resume: resume)
        try client.flush()

        let target = client.playTargetForMovie(metaId: "tt0000001")
        #expect(target.kind == .resume)
        #expect(target.resumeAt == 210.0)
        #expect(target.label.hasPrefix("Resume"))

        #expect(sink.events.contains(.libraryChanged))
        #expect(sink.events.contains(.progressChanged(metaId: "tt0000001")))

        let reopened = try PolarClient(paths: paths, secrets: keychain, events: nil)
        #expect(reopened.inLibrary(id: "tt0000001") == true)
        #expect(reopened.continueWatching().count == 1)
        #expect(reopened.homeShelves().first?.title == "Because you watched Big Buck Bunny")

        #expect(try reopened.toggleLibrary(item: title) == false)
        #expect(reopened.inLibrary(id: "tt0000001") == false)
    }

    @Test("PolarClient stores API keys in the Keychain vault and strips them from polarity.json")
    func vaultStoresSecretsOutsideDiskFile() throws {
        let (root, paths) = makeTempPaths()
        defer { try? FileManager.default.removeItem(at: root) }

        let keychain = InMemoryKeychainStore()
        let sink = RecordingEventSink()
        let client = try PolarClient(paths: paths, secrets: keychain, events: sink)

        try client.setTmdb(key: "TOKEN", language: "en-US")
        try client.flush()

        #expect(client.secretsPlace() == .keychain)
        #expect(client.indexSource() == "TMDB")
        #expect(sink.events.contains(.settingsChanged))

        let diskPath = URL(fileURLWithPath: paths.dataDir).appendingPathComponent("polarity.json")
        let diskJson = try String(contentsOf: diskPath, encoding: .utf8)
        #expect(!diskJson.contains("\"TOKEN\""))
        #expect(diskJson.contains("\"secretsInKeychain\":true"))

        let reopened = try PolarClient(paths: paths, secrets: keychain, events: nil)
        #expect(reopened.indexSource() == "TMDB")
        let settingsJson = try reopened.settingsJson()
        #expect(settingsJson.contains("\"TOKEN\""))
    }

    @Test("KeychainSecretStore roundtrips bytes through iOS Security.framework")
    func iosKeychainSecretStoreRoundtrips() throws {
        let service = "app.getpolar.desktop.test.\(UUID().uuidString)"
        let store = KeychainSecretStore(service: service)
        let key = "polar.test.entry"
        let payload = Data("polarity-keychain-check".utf8)
        defer { try? store.delete(name: key) }

        do {
            try store.set(name: key, value: payload)
            let fetched = try store.get(name: key)
            #expect(fetched == payload)
            try store.delete(name: key)
            let afterDelete = try store.get(name: key)
            #expect(afterDelete == nil)
        } catch KeychainError.Unavailable {
            // Environments without Keychain entitlements report Unavailable cleanly so Vault falls back.
            #expect(Bool(true))
        }
    }

    @Test("InMemoryKeychainStore supports set, overwrite, delete, and missing key reads")
    func inMemoryKeychainCrud() throws {
        let store = InMemoryKeychainStore()
        #expect(try store.get(name: "missing") == nil)

        try store.set(name: "k1", value: Data("v1".utf8))
        #expect(try store.get(name: "k1") == Data("v1".utf8))

        try store.set(name: "k1", value: Data("v2".utf8))
        #expect(try store.get(name: "k1") == Data("v2".utf8))

        try store.delete(name: "k1")
        #expect(try store.get(name: "k1") == nil)
    }

    @Test("PolarClient movie playTarget transitions cleanly from start to resume")
    func moviePlayTargetLifecycle() throws {
        let (root, paths) = makeTempPaths()
        defer { try? FileManager.default.removeItem(at: root) }

        let client = try PolarClient(paths: paths, secrets: InMemoryKeychainStore(), events: nil)
        let fresh = client.playTargetForMovie(metaId: "tt0000500")
        #expect(fresh.kind == .start)
        #expect(fresh.resumeAt == nil)

        let resume = Resume(
            metaId: "tt0000500",
            videoId: "tt0000500",
            kind: "movie",
            name: "Tears of Steel",
            poster: nil,
            background: nil,
            season: nil,
            episode: nil,
            episodeTitle: nil,
            position: 180,
            duration: 734,
            streamJson: "",
            updatedAt: 100
        )
        try client.saveProgress(resume: resume)
        let mid = client.playTargetForMovie(metaId: "tt0000500")
        #expect(mid.kind == .resume)
        #expect(mid.resumeAt == 180)
    }
}
