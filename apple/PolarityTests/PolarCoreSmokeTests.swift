import Foundation
import PolarKit
import Testing

@Suite("Phase 0 PolarCore UniFFI & Libmpv Smoke Tests")
struct PolarCoreSmokeTests {
    @Test("coreInfo reports workspace version and linked core crates")
    func coreInfoReportsMetadata() {
        let info = coreInfo()
        #expect(!info.version.isEmpty)
        #expect(!info.targetOs.isEmpty)
        #expect(!info.targetArch.isEmpty)
        #expect(info.crates.contains("polar-app"))
        #expect(info.crates.contains("polar-player"))
    }

    @Test("playerOptions exposes iOS mpv defaults")
    func playerOptionsContainDefaults() {
        let opts = Dictionary(uniqueKeysWithValues: playerOptions().map { ($0.name, $0.value) })
        #expect(opts["vo"] == "libmpv")
        #expect(opts["hwdec"] == "videotoolbox-copy")
        #expect(opts["ao"] == "audiounit")
        #expect(opts["ytdl"] == "no")
    }

    @Test("PolarClient persists and reloads watch progress in a temp directory")
    func clientPersistsProgressInTempDir() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polarity-ios-test-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let paths = ClientPaths(
            dataDir: tempDir.appendingPathComponent("data", isDirectory: true).path,
            cacheDir: tempDir.appendingPathComponent("cache", isDirectory: true).path,
            downloadsDir: tempDir.appendingPathComponent("downloads", isDirectory: true).path
        )
        let secrets = InMemoryKeychainStore()
        let client = try PolarClient(paths: paths, secrets: secrets, events: nil)
        #expect(client.storageProblem() == nil)
        #expect(client.continueWatching().isEmpty)

        let entry = Resume(
            metaId: "tt0000001",
            videoId: "tt0000001",
            kind: "movie",
            name: "Big Buck Bunny",
            poster: nil,
            background: nil,
            season: nil,
            episode: nil,
            episodeTitle: nil,
            position: 120.0,
            duration: 600.0,
            streamJson: "",
            updatedAt: 0
        )
        try client.saveProgress(resume: entry)
        try client.flush()

        let reopened = try PolarClient(paths: paths, secrets: secrets, events: nil)
        let items = reopened.continueWatching()
        #expect(items.count == 1)
        #expect(items.first?.metaId == "tt0000001")
        #expect(items.first?.position == 120.0)
    }

    @Test("LibmpvProbe returns clean fallback when probing a bundle without Libmpv.framework")
    func libmpvProbeFallsBackCleanly() {
        let emptyBundle = Bundle(for: BundleAnchor.self)
        let result = LibmpvProbe.probe(bundle: emptyBundle)
        #expect(!result.isLoaded)
    }

    @Test("LibmpvProbe verifies dlopen when Libmpv.framework is embedded in the host app")
    func libmpvProbeLoadsEmbeddedFrameworkWhenPresent() throws {
        let candidate = Bundle.main.privateFrameworksURL?
            .appendingPathComponent("Libmpv.framework/Libmpv")
        let hasEmbeddedMpv = candidate.map { FileManager.default.fileExists(atPath: $0.path) } ?? false
        let result = LibmpvProbe.probe(bundle: .main)
        if hasEmbeddedMpv {
            guard case let .loaded(apiVersion, _, hasLicenseBundle) = result else {
                Issue.record("Expected Libmpv.framework to dlopen cleanly, got: \(result)")
                return
            }
            #expect(!apiVersion.isEmpty && apiVersion != "unknown")
            #expect(hasLicenseBundle)
        } else {
            #expect(!result.isLoaded)
        }
    }

    @Test("CoreSmokeSnapshot collects Rust core diagnostics in a temp directory")
    func smokeSnapshotCollectsDiagnostics() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polarity-ios-smoke-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let snapshot = try CoreSmokeSnapshot.collect(dataDirectory: tempDir)
        #expect(!snapshot.version.isEmpty)
        #expect(snapshot.playerOptionCount > 0)
        #expect(snapshot.storageProblem == nil)
    }
}

private final class BundleAnchor {}
