import Darwin
import Foundation
import Observation
@_exported import PolarFFI

/// Strict redaction helpers for diagnostics and support logs.
public enum CoreDiagnostics {
    private static let sensitiveURLTokens = [
        "token=", "access_token=", "refresh_token=", "api_key=", "apikey=", "key=",
        "secret=", "password=", "pass=", "auth=", "signature=", "sig=", "jwt=",
        "manifest.json",
    ]

    private static let localHostNames: Set<String> = [
        "localhost",
        "metadata",
        "metadata.google.internal",
        "metadata.goog",
        "instance-data",
        "broadcasthost",
        "ip6-localhost",
        "ip6-loopback",
    ]

    private static let localHostSuffixes = [
        ".localhost",
        ".local",
        ".lan",
        ".home",
        ".home.arpa",
        ".internal",
        ".intranet",
        ".corp",
        ".localdomain",
    ]

    // Precompiled regular expressions for full-string redaction (including `key=value` tokens).
    private static let urlRegex = try! NSRegularExpression(
        pattern: #"(?i)(?<![A-Za-z0-9])(?:https?|stremio|wss?|ftp|file)://(?:\[[0-9A-Za-z:.%_-]+\]|[^\s"'<>)\[\]])+"#
    )
    private static let pathRegex = try! NSRegularExpression(
        pattern: #"(?<![A-Za-z0-9_])/(?:Users|var|private|tmp|Applications|Library|home|Volumes|System|etc)/(?:[^\s"'<>)\],;]+(?: [^\s"'<>)\],;/]+/)*[^\s"'<>)\],;]*)"#
    )
    private static let emailRegex = try! NSRegularExpression(
        pattern: #"(?<![A-Za-z0-9._%+-])[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}(?![A-Za-z0-9.-])"#
    )
    private static let ipv4Regex = try! NSRegularExpression(
        pattern: #"(?<![0-9.])(\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3})(?::\d{1,5})?(?![0-9.])"#
    )
    private static let bracketedIPv6Regex = try! NSRegularExpression(
        pattern: #"\[([0-9A-Fa-f:.]+(?:%[0-9A-Za-z._-]+)?)\](?::\d{1,5})?"#
    )
    private static let bareIPv6Regex = try! NSRegularExpression(
        pattern: #"(?<![A-Za-z0-9_:])((?:[0-9A-Fa-f]{0,4}:){2,7}[0-9A-Fa-f:.]{0,15}(?:%[0-9A-Za-z._-]+)?)(?![A-Za-z0-9_:])"#
    )
    private static let bearerRegex = try! NSRegularExpression(
        pattern: #"(?i)\b(Bearer|Token)\s+[A-Za-z0-9._~+/=-]{8,}"#
    )
    private static let jwtRegex = try! NSRegularExpression(
        pattern: #"(?<![A-Za-z0-9_-])eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}(?![A-Za-z0-9_-])"#
    )
    private static let headerSecretRegex = try! NSRegularExpression(
        pattern: #"(?i)\b(api[_-]?key|x-api-key|access[_-]?token|refresh[_-]?token|client[_-]?secret|authorization)\s*([:=])\s*(?:Bearer\s+)?[^\s"',;)\]}>]+"#
    )

    private static let coreErrorWrapperRegex = try! NSRegularExpression(
        pattern: #"^(?:PolarFFI\.)?CoreError\.(?:Network|Unsupported|Storage)\(message:\s*"((?:[^"\\]|\\.)*)"\)$"#,
        options: [.dotMatchesLineSeparators]
    )

    /// Unwraps UniFFI's `PolarFFI.CoreError.<Case>(message: "...")` reflection string into the inner message.
    private static func unwrapCoreErrorMessage(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed == "PolarFFI.CoreError.NotFound" || trimmed == "CoreError.NotFound" {
            return "Not found."
        }
        let range = NSRange(trimmed.startIndex..<trimmed.endIndex, in: trimmed)
        guard let match = coreErrorWrapperRegex.firstMatch(in: trimmed, range: range),
              match.numberOfRanges >= 2,
              let innerRange = Range(match.range(at: 1), in: trimmed) else {
            return raw
        }
        let inner = String(trimmed[innerRange])
            .replacingOccurrences(of: #"\""#, with: "\"")
            .replacingOccurrences(of: #"\\"#, with: "\\")
            .replacingOccurrences(of: #"\n"#, with: "\n")
        return inner.isEmpty ? "Something went wrong." : inner
    }

    /// Strips local paths, home directories, email addresses, URL credentials/tokens, and
    /// private/loopback/link-local/ULA IPv4 & IPv6 addresses across the full input string.
    public static func redact(_ input: String, extraPaths: [String] = []) -> String {
        var text = unwrapCoreErrorMessage(input)
        for path in extraPaths where !path.isEmpty {
            text = text.replacingOccurrences(of: path, with: "[redacted-path]")
        }
        let home = NSHomeDirectory()
        if !home.isEmpty && home != "/" {
            text = text.replacingOccurrences(of: home, with: "[redacted-path]")
        }

        // 1. Redact `file://` URLs and any URL carrying credentials, sensitive query/path tokens,
        //    or pointing at a private/loopback/link-local/local host.
        text = replaceMatches(in: text, regex: urlRegex) { full, _ in
            let lower = full.lowercased()
            if lower.hasPrefix("file://") {
                return "[redacted-path]"
            }
            if isSensitiveOrNonPublicURL(full) {
                return "[redacted]"
            }
            return nil
        }

        // 2. Redact filesystem paths (including `path=/var/...` and macOS paths with spaces).
        text = replaceMatches(in: text, regex: pathRegex) { _, _ in
            "[redacted-path]"
        }

        // 3. Redact email addresses anywhere in the string.
        text = replaceMatches(in: text, regex: emailRegex) { _, _ in
            "[redacted]"
        }

        // 4. Redact bracketed private/loopback/link-local/ULA/IPv4-mapped IPv6 literals first
        //    so IPv4-mapped addresses like `[::ffff:192.168.1.5]` redact as one token.
        text = replaceMatches(in: text, regex: bracketedIPv6Regex) { _, groups in
            guard let ip = groups.first, isNonPublicIPv6(ip) == true else { return nil }
            return "[redacted]"
        }

        // 5. Redact unbracketed private/loopback/link-local/ULA/IPv4-mapped IPv6 literals.
        text = replaceMatches(in: text, regex: bareIPv6Regex) { _, groups in
            guard let ip = groups.first, ip != "::", isNonPublicIPv6(ip) == true else { return nil }
            return "[redacted]"
        }

        // 6. Redact private, loopback, link-local, CGNAT, and reserved IPv4 literals.
        text = replaceMatches(in: text, regex: ipv4Regex) { _, groups in
            guard let ip = groups.first,
                  let octets = parseIPv4Address(ip, allowNonCanonical: false),
                  isNonPublicIPv4(octets.0, octets.1, octets.2, octets.3)
            else { return nil }
            return "[redacted]"
        }

        // 7. Redact inline auth headers / secret key=value pairs outside URLs.
        text = replaceMatches(in: text, regex: headerSecretRegex) { _, groups in
            guard groups.count >= 2 else { return "[redacted]" }
            return "\(groups[0])\(groups[1])[redacted]"
        }

        // 8. Redact standalone `Bearer <token>` / `Token <token>` credentials.
        text = replaceMatches(in: text, regex: bearerRegex) { _, groups in
            let scheme = groups.first ?? "Bearer"
            return "\(scheme) [redacted]"
        }

        // 9. Redact raw JWTs (`eyJ... . ... . ...`) anywhere in the string.
        text = replaceMatches(in: text, regex: jwtRegex) { _, _ in
            "[redacted]"
        }

        return text
    }

    private static func replaceMatches(
        in text: String,
        regex: NSRegularExpression,
        replacement: (_ fullMatch: String, _ captureGroups: [String]) -> String?
    ) -> String {
        let ns = text as NSString
        let matches = regex.matches(in: text, range: NSRange(location: 0, length: ns.length))
        guard !matches.isEmpty else { return text }
        var result = text
        for match in matches.reversed() {
            let fullRange = match.range
            guard fullRange.location != NSNotFound else { continue }
            let fullStr = ns.substring(with: fullRange)
            var groups: [String] = []
            if match.numberOfRanges > 1 {
                for idx in 1..<match.numberOfRanges {
                    let r = match.range(at: idx)
                    if r.location != NSNotFound {
                        groups.append(ns.substring(with: r))
                    }
                }
            }
            if let rep = replacement(fullStr, groups), let swiftRange = Range(fullRange, in: result) {
                result.replaceSubrange(swiftRange, with: rep)
            }
        }
        return result
    }

    private static func isSensitiveOrNonPublicURL(_ rawURL: String) -> Bool {
        let trimmed = rawURL.trimmingCharacters(in: CharacterSet(charactersIn: ".,;"))
        let lower = trimmed.lowercased()
        if let range = lower.range(of: "://") {
            let rest = lower[range.upperBound...]
            let authority = rest.split(separator: "/", maxSplits: 1).first ?? ""
            if authority.contains("@") { return true }
        }
        if sensitiveURLTokens.contains(where: { lower.contains($0) }) {
            return true
        }
        if let comps = URLComponents(string: trimmed), let host = comps.host, !host.isEmpty {
            if comps.user != nil || comps.password != nil {
                return true
            }
            if isNonPublicHost(host) {
                return true
            }
        } else if let range = trimmed.range(of: "://") {
            // Fallback authority host extraction when URLComponents fails (e.g. unescaped brackets/zone IDs).
            let rest = trimmed[range.upperBound...]
            let authority = String(rest.split(separator: "/", maxSplits: 1).first ?? "")
            if authority.hasPrefix("["), let close = authority.firstIndex(of: "]") {
                let host = String(authority[authority.index(after: authority.startIndex)..<close])
                if isNonPublicHost(host) { return true }
            } else {
                let host = String(authority.split(separator: ":", maxSplits: 1).first ?? "")
                if !host.isEmpty && isNonPublicHost(host) { return true }
            }
        }
        return false
    }

    /// Returns `true` when `rawHost` is localhost, a local/internal domain, cloud metadata host,
    /// single-label name, or any private/loopback/link-local/ULA/CGNAT/reserved IPv4 or IPv6 address.
    public static func isNonPublicHost(_ rawHost: String) -> Bool {
        let trimmed = rawHost.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return true }
        let wasBracketed = trimmed.hasPrefix("[") || trimmed.hasSuffix("]")
        var h = trimmed.lowercased()
        if h.hasPrefix("[") && h.hasSuffix("]") && h.count >= 2 {
            h = String(h.dropFirst().dropLast())
        }
        while h.hasSuffix(".") {
            h.removeLast()
        }
        guard !h.isEmpty else { return true }
        if h.contains("@") || h.rangeOfCharacter(from: .whitespacesAndNewlines) != nil || h.rangeOfCharacter(from: .controlCharacters) != nil {
            return true
        }
        if localHostNames.contains(h) || localHostSuffixes.contains(where: { h.hasSuffix($0) }) {
            return true
        }
        if let nonPublicV6 = isNonPublicIPv6(h) {
            return nonPublicV6
        }
        if h.contains(":") || wasBracketed {
            return true
        }
        if let octets = parseIPv4Address(h, allowNonCanonical: true) {
            return isNonPublicIPv4(octets.0, octets.1, octets.2, octets.3)
        }
        if !h.contains(".") {
            return true
        }
        return false
    }

    internal static func parseIPv4Address(_ host: String, allowNonCanonical: Bool) -> (UInt8, UInt8, UInt8, UInt8)? {
        var addr = in_addr()
        let ptonOK = host.withCString { inet_pton(AF_INET, $0, &addr) == 1 }
        let parsed: Bool
        if ptonOK {
            parsed = true
        } else if allowNonCanonical {
            parsed = host.withCString { inet_aton($0, &addr) != 0 }
        } else {
            parsed = false
        }
        guard parsed else { return nil }
        let v = UInt32(bigEndian: addr.s_addr)
        return (
            UInt8((v >> 24) & 0xFF),
            UInt8((v >> 16) & 0xFF),
            UInt8((v >> 8) & 0xFF),
            UInt8(v & 0xFF)
        )
    }

    internal static func isNonPublicIPv4(_ a: UInt8, _ b: UInt8, _ c: UInt8, _ d: UInt8) -> Bool {
        _ = d
        if a == 0 { return true } // 0.0.0.0/8
        if a == 10 { return true } // 10.0.0.0/8
        if a == 100 && (64...127).contains(b) { return true } // 100.64.0.0/10 (CGNAT / IMDS)
        if a == 127 { return true } // 127.0.0.0/8 (loopback)
        if a == 169 && b == 254 { return true } // 169.254.0.0/16 (link-local / cloud IMDS)
        if a == 172 && (16...31).contains(b) { return true } // 172.16.0.0/12
        if a == 192 && b == 0 && c == 0 { return true } // 192.0.0.0/24
        if a == 192 && b == 0 && c == 2 { return true } // 192.0.2.0/24
        if a == 192 && b == 168 { return true } // 192.168.0.0/16
        if a == 198 && (b == 18 || b == 19) { return true } // 198.18.0.0/15
        if a == 198 && b == 51 && c == 100 { return true } // 198.51.100.0/24
        if a == 203 && b == 0 && c == 113 { return true } // 203.0.113.0/24
        if a >= 224 { return true } // multicast / reserved / broadcast
        return false
    }

    /// Returns `nil` when `raw` is not a valid IPv6 literal, `true` when non-public, `false` when globally routable.
    internal static func isNonPublicIPv6(_ raw: String) -> Bool? {
        var s = raw
        if s.hasPrefix("[") && s.hasSuffix("]") && s.count >= 2 {
            s = String(s.dropFirst().dropLast())
        }
        let hadZone: Bool
        if let pct = s.firstIndex(of: "%") {
            s = String(s[..<pct])
            hadZone = true
        } else {
            hadZone = false
        }
        var addr = in6_addr()
        let ok = s.withCString { inet_pton(AF_INET6, $0, &addr) == 1 }
        guard ok else { return nil }
        if hadZone { return true }

        let b = withUnsafeBytes(of: &addr) { Array($0) }
        guard b.count == 16 else { return true }
        let allZero = b.allSatisfy { $0 == 0 }
        if allZero { return true } // ::
        if b[0..<15].allSatisfy({ $0 == 0 }) && b[15] == 1 { return true } // ::1 loopback
        if b[0] == 0xFF { return true } // ff00::/8 multicast
        if b[0] == 0xFE && (b[1] & 0xC0) == 0x80 { return true } // fe80::/10 link-local
        if b[0] == 0xFE && (b[1] & 0xC0) == 0xC0 { return true } // fec0::/10 site-local
        if (b[0] & 0xFE) == 0xFC { return true } // fc00::/7 ULA (incl. fd00:ec2::254)
        // IPv4-mapped ::ffff:0:0/96
        if b[0..<10].allSatisfy({ $0 == 0 }) && b[10] == 0xFF && b[11] == 0xFF {
            return isNonPublicIPv4(b[12], b[13], b[14], b[15])
        }
        // IPv4-translated ::ffff:0:0:0/96
        if b[0..<8].allSatisfy({ $0 == 0 }) && b[8] == 0xFF && b[9] == 0xFF && b[10] == 0 && b[11] == 0 {
            return isNonPublicIPv4(b[12], b[13], b[14], b[15])
        }
        // Deprecated IPv4-compatible ::/96
        if b[0..<12].allSatisfy({ $0 == 0 }) { return true }
        // NAT64 64:ff9b::/96 and 64:ff9b:1::/48
        if b[0] == 0x00 && b[1] == 0x64 && b[2] == 0xFF && b[3] == 0x9B {
            if b[4..<12].allSatisfy({ $0 == 0 }) { return true }
            if b[4] == 0x00 && b[5] == 0x01 { return true }
        }
        // 6to4 2002::/16
        if b[0] == 0x20 && b[1] == 0x02 { return true }
        // Teredo 2001::/32
        if b[0] == 0x20 && b[1] == 0x01 && b[2] == 0x00 && b[3] == 0x00 { return true }
        // Documentation 2001:db8::/32
        if b[0] == 0x20 && b[1] == 0x01 && b[2] == 0x0D && b[3] == 0xB8 { return true }
        // Discard 100::/64
        if b[0] == 0x01 && b[1] == 0x00 && b[2..<8].allSatisfy({ $0 == 0 }) { return true }
        return false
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

    /// Collects diagnostics from an already-open `PolarClient` without instantiating a second database handle.
    public static func collect(
        client: PolarClient,
        extraRedactionPaths: [String] = [],
        bundle: Bundle = .main
    ) -> CoreSmokeSnapshot {
        let info = coreInfo()
        let options = playerOptions()
        let indexSource = client.indexSource()
        let shelfCount = client.homeShelves().count
        let secretsPlace: String = switch client.secretsPlace() {
        case .keychain: "Keychain"
        case .file: "File"
        case .unreadable: "Unreadable"
        }
        let storageProblem = client.storageProblem().map {
            CoreDiagnostics.redact($0, extraPaths: extraRedactionPaths)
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

    /// Collects runtime metadata without touching storage (used when no live `PolarClient` is available).
    public static func collectWithoutClient(bundle: Bundle = .main) -> CoreSmokeSnapshot {
        let info = coreInfo()
        let options = playerOptions()
        let libmpv = LibmpvProbe.probe(bundle: bundle)
        return CoreSmokeSnapshot(
            version: info.version,
            targetOS: info.targetOs,
            targetArch: info.targetArch,
            crates: info.crates,
            indexSource: "Unavailable",
            playerOptionCount: options.count,
            shelfCount: 0,
            secretsPlace: "Unavailable",
            storageProblem: nil,
            libmpv: libmpv
        )
    }

    public static func collect(
        dataDirectory: URL,
        secrets: (any KeychainStore)? = nil,
        bundle: Bundle = .main
    ) throws -> CoreSmokeSnapshot {
        let paths = ClientPaths(
            dataDir: dataDirectory.path,
            cacheDir: dataDirectory.appendingPathComponent("cache", isDirectory: true).path,
            downloadsDir: dataDirectory.appendingPathComponent("downloads", isDirectory: true).path
        )
        let client = try PolarClient(paths: paths, secrets: secrets, events: nil)
        return collect(
            client: client,
            extraRedactionPaths: [paths.dataDir, paths.cacheDir, paths.downloadsDir],
            bundle: bundle
        )
    }
}

/// Observable diagnostics state backing the Diagnostics / Smoke view.
@Observable
@MainActor
public final class SmokeDiagnostics {
    public private(set) var snapshot: CoreSmokeSnapshot?
    public private(set) var loadError: String?
    public private(set) var isLoading: Bool = false
    public var lastDeepLink: URL?

    private static weak var sharedClient: PolarClient?
    private weak var boundClient: PolarClient?
    private var refreshTask: Task<Void, Never>?

    public init(client: PolarClient? = nil) {
        self.boundClient = client
    }

    /// Registers the active app `PolarClient` weakly so `SmokeDiagnostics` never opens a duplicate
    /// SQLite / `DownloadManager` instance against the live sandbox directory.
    internal static func registerSharedClient(_ client: PolarClient?) {
        sharedClient = client
    }

    public func bind(client: PolarClient?) {
        boundClient = client
    }

    /// Collects diagnostics off `@MainActor` using the provided or active `PolarClient`.
    public func refresh(client: PolarClient? = nil, bundle: Bundle = .main) {
        if let client {
            boundClient = client
        }
        let targetClient = client ?? boundClient ?? Self.sharedClient
        let bundleURL = bundle.bundleURL
        let extraPaths: [String] = (try? PolarClient.defaultPaths()).map {
            [$0.dataDir, $0.cacheDir, $0.downloadsDir]
        } ?? []

        refreshTask?.cancel()
        isLoading = true
        refreshTask = Task { @MainActor [weak self] in
            let collected = await Task.detached(priority: .userInitiated) {
                let resolvedBundle = Bundle(url: bundleURL) ?? .main
                if let targetClient {
                    return CoreSmokeSnapshot.collect(
                        client: targetClient,
                        extraRedactionPaths: extraPaths,
                        bundle: resolvedBundle
                    )
                }
                return CoreSmokeSnapshot.collectWithoutClient(bundle: resolvedBundle)
            }.value
            guard let self, !Task.isCancelled else { return }
            self.snapshot = collected
            self.loadError = nil
            self.isLoading = false
        }
    }

    /// Async variant of `refresh(client:bundle:)` for callers that want to await completion.
    public func refreshAsync(client: PolarClient? = nil, bundle: Bundle = .main) async {
        refresh(client: client, bundle: bundle)
        await refreshTask?.value
    }
}
