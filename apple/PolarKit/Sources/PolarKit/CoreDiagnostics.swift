import Foundation
import Observation
@_exported import PolarFFI

/// Immutable snapshot of runtime diagnostics from Rust (`PolarClient` / `PolarFFI`) and `LibmpvProbe`.
public struct CoreSmokeSnapshot: Sendable, Equatable {
    public let version: String
    public let targetOS: String
    public let targetArch: String
    public let crates: [String]
    public let indexSource: String
    public let playerOptionCount: Int
    public let shelfCount: Int
    public let secretsPlace: String
    public let storageProblem: String?
    public let libmpv: LibmpvProbeResult

    public static func collect(
        dataDirectory: URL,
        secrets: (any KeychainStore)? = nil,
        bundle: Bundle = .main
    ) throws -> CoreSmokeSnapshot {
        let info = coreInfo()
        let options = playerOptions()
        let paths = ClientPaths(
            dataDir: dataDirectory.path,
            cacheDir: dataDirectory.appendingPathComponent("cache", isDirectory: true).path,
            downloadsDir: dataDirectory.appendingPathComponent("downloads", isDirectory: true).path
        )
        let client = try PolarClient(paths: paths, secrets: secrets, events: nil)
        let indexSource = client.indexSource()
        let shelfCount = client.homeShelves().count
        let secretsPlace: String = switch client.secretsPlace() {
        case .keychain: "Keychain"
        case .file: "File"
        case .unreadable: "Unreadable"
        }
        let storageProblem = client.storageProblem()
        let libmpv = LibmpvProbe.probe(bundle: bundle)
        return CoreSmokeSnapshot(
            version: info.version,
            targetOS: info.targetOs,
            targetArch: info.targetArch,
            crates: info.crates,
            indexSource: indexSource,
            playerOptionCount: options.count,
            shelfCount: shelfCount,
            secretsPlace: secretsPlace,
            storageProblem: storageProblem,
            libmpv: libmpv
        )
    }
}

/// Observable diagnostics state backing the Phase 0/1 smoke view.
@Observable
@MainActor
public final class SmokeDiagnostics {
    public private(set) var snapshot: CoreSmokeSnapshot?
    public private(set) var loadError: String?
    public var lastDeepLink: URL?

    public init() {}

    public func refresh(bundle: Bundle = .main) {
        do {
            let support = try FileManager.default.url(
                for: .applicationSupportDirectory,
                in: .userDomainMask,
                appropriateFor: nil,
                create: true
            )
            let dataDir = support.appendingPathComponent("Polarity", isDirectory: true)
            snapshot = try CoreSmokeSnapshot.collect(
                dataDirectory: dataDir,
                secrets: KeychainSecretStore(),
                bundle: bundle
            )
            loadError = nil
        } catch {
            snapshot = nil
            loadError = error.localizedDescription
        }
    }
}
