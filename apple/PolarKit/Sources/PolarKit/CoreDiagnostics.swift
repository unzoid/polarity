import Foundation
import Observation
@_exported import PolarFFI

/// Strict redaction helpers for diagnostics and support logs (AGENTS.md rule 10).
public enum CoreDiagnostics {
    private static let pathPrefixes = [
        "/Users/", "/var/", "/private/", "/tmp/", "/Applications/", "/Library/", "/home/", "file://",
    ]
    private static let sensitiveURLTokens = [
        "token=", "api_key=", "apikey=", "key=", "secret=", "password=", "pass=", "manifest.json",
    ]

    /// Strips local paths, home directories, email addresses, URL credentials/tokens, and private LAN IPs.
    public static func redact(_ input: String, extraPaths: [String] = []) -> String {
        var text = input
        for path in extraPaths where !path.isEmpty {
            text = text.replacingOccurrences(of: path, with: "[redacted-path]")
        }
        let home = NSHomeDirectory()
        if !home.isEmpty && home != "/" {
            text = text.replacingOccurrences(of: home, with: "[redacted-path]")
        }

        let lines = text.split(separator: "\n", omittingEmptySubsequences: false)
        return lines.map { line in
            line.split(separator: " ", omittingEmptySubsequences: false)
                .map { redactToken(String($0)) }
                .joined(separator: " ")
        }.joined(separator: "\n")
    }

    private static func redactToken(_ token: String) -> String {
        let trimSet = CharacterSet(charactersIn: "()[]{}\"',;")
        let core = token.trimmingCharacters(in: trimSet)
        guard !core.isEmpty else { return token }
        if looksLikePath(core) || looksLikeEmail(core) || looksLikeSensitiveURL(core) || looksLikePrivateIP(core) {
            return token.replacingOccurrences(of: core, with: "[redacted]")
        }
        return token
    }

    private static func looksLikePath(_ s: String) -> Bool {
        pathPrefixes.contains { s.hasPrefix($0) }
    }

    private static func looksLikeEmail(_ s: String) -> Bool {
        guard !s.contains("://"), let at = s.firstIndex(of: "@") else { return false }
        let local = s[..<at]
        let domain = s[s.index(after: at)...]
        return !local.isEmpty && domain.contains(".") && domain.count >= 3
    }

    private static func looksLikeSensitiveURL(_ s: String) -> Bool {
        let lower = s.lowercased()
        guard lower.hasPrefix("http://") || lower.hasPrefix("https://") || lower.hasPrefix("stremio://") else {
            return false
        }
        if let range = lower.range(of: "://") {
            let rest = lower[range.upperBound...]
            let authority = rest.split(separator: "/", maxSplits: 1).first ?? ""
            if authority.contains("@") { return true }
        }
        return sensitiveURLTokens.contains { lower.contains($0) }
    }

    private static func looksLikePrivateIP(_ s: String) -> Bool {
        let host = s.split(separator: ":", maxSplits: 1).first.map(String.init) ?? s
        let parts = host.split(separator: ".")
        guard parts.count == 4,
              let a = UInt8(parts[0]),
              let b = UInt8(parts[1]),
              UInt8(parts[2]) != nil,
              UInt8(parts[3]) != nil else {
            return false
        }
        return a == 10 || (a == 192 && b == 168) || (a == 172 && (16...31).contains(b))
    }
}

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
        let storageProblem = client.storageProblem().map {
            CoreDiagnostics.redact($0, extraPaths: [paths.dataDir, paths.cacheDir, paths.downloadsDir])
        }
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
            loadError = CoreDiagnostics.redact(error.localizedDescription)
        }
    }
}
