import Darwin
import Foundation

/// Outcome of probing for the dynamically embedded LGPL `Libmpv.framework` at runtime.
public enum LibmpvProbeResult: Sendable, Equatable {
    case loaded(apiVersion: String, path: String, hasLicenseBundle: Bool)
    case unavailable(reason: String, fallback: String)

    public var isLoaded: Bool {
        if case .loaded = self { return true }
        return false
    }

    public var summary: String {
        switch self {
        case let .loaded(apiVersion, _, hasLicenseBundle):
            let licenseNote = hasLicenseBundle ? "LGPL notices bundled" : "LGPL notices missing"
            return "Loaded (mpv API \(apiVersion), \(licenseNote))"
        case let .unavailable(_, fallback):
            return "Not bundled (\(fallback))"
        }
    }
}

/// Verifies runtime `dlopen` loading of `Libmpv.framework` without compile-time linking,
/// preserving LGPL dynamic-replacement support and a clean fallback when not bundled.
public enum LibmpvProbe {
    private typealias MpvClientAPIVersionFn = @convention(c) () -> UInt

    /// Process-wide cached probe result for `Bundle.main` so SwiftUI `body` renders never repeat
    /// `dlopen`/`dlclose` or disk lookups on `@MainActor`.
    public static let cached: LibmpvProbeResult = probeUncached(bundle: .main)

    /// Attempts to open `Libmpv.framework/Libmpv` inside `bundle` and query `mpv_client_api_version`.
    /// Results for `Bundle.main` are served from `cached` without repeated `dlopen`/`dlclose` I/O.
    public static func probe(bundle: Bundle = .main) -> LibmpvProbeResult {
        if bundle === Bundle.main {
            return cached
        }
        return probeUncached(bundle: bundle)
    }

    private static func probeUncached(bundle: Bundle) -> LibmpvProbeResult {
        guard let frameworksURL = bundle.privateFrameworksURL else {
            return .unavailable(
                reason: "Bundle has no private Frameworks directory.",
                fallback: "AVPlayer fallback ready"
            )
        }

        let candidate = frameworksURL.appendingPathComponent("Libmpv.framework/Libmpv")
        guard FileManager.default.fileExists(atPath: candidate.path) else {
            return .unavailable(
                reason: "Libmpv.framework is not embedded in this build.",
                fallback: "AVPlayer fallback ready"
            )
        }

        guard let handle = dlopen(candidate.path, RTLD_NOW | RTLD_LOCAL) else {
            let err = dlerror().map { String(cString: $0) } ?? "unknown dlopen error"
            return .unavailable(
                reason: "dlopen failed: \(err)",
                fallback: "AVPlayer fallback ready"
            )
        }
        defer { dlclose(handle) }

        let apiVersion: String
        if let sym = dlsym(handle, "mpv_client_api_version") {
            let fn = unsafeBitCast(sym, to: MpvClientAPIVersionFn.self)
            let raw = fn()
            let major = raw >> 16
            let minor = raw & 0xFFFF
            apiVersion = "\(major).\(minor)"
        } else {
            apiVersion = "unknown"
        }

        let licenseURL = bundle.url(forResource: "BUNDLED", withExtension: "txt", subdirectory: "licenses/mpv")
        let hasLicenseBundle = licenseURL.map { FileManager.default.fileExists(atPath: $0.path) } ?? false

        return .loaded(
            apiVersion: apiVersion,
            path: candidate.path,
            hasLicenseBundle: hasLicenseBundle
        )
    }
}
