import Foundation
import PolarFFI
import Security

/// Native iOS/iPadOS Keychain bridge implementing UniFFI's [`KeychainStore`] via `Security.framework`.
/// Uses the same service identifier (`app.getpolar.desktop`) as `src-tauri/src/ios/keys.m` so
/// credentials survive migration cleanly.
public final class KeychainSecretStore: KeychainStore, Sendable {
    public let service: String
    private let writeLock = NSLock()

    public init(service: String = "app.getpolar.desktop") {
        self.service = service
    }

    public func get(name: String) throws -> Data? {
        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: name,
            kSecReturnData: true,
            kSecMatchLimit: kSecMatchLimitOne,
        ]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        switch status {
        case errSecSuccess:
            return result as? Data
        case errSecItemNotFound:
            return nil
        default:
            throw mapStatus(status)
        }
    }

    public func set(name: String, value: Data) throws {
        writeLock.lock()
        defer { writeLock.unlock() }

        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: name,
        ]
        let attributes: [CFString: Any] = [
            kSecValueData: value,
            kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        let updateStatus = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if updateStatus == errSecSuccess {
            return
        }
        if updateStatus != errSecItemNotFound {
            throw mapStatus(updateStatus)
        }

        var addQuery = query
        addQuery[kSecValueData] = value
        addQuery[kSecAttrAccessible] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let addStatus = SecItemAdd(addQuery as CFDictionary, nil)
        if addStatus == errSecSuccess {
            return
        }
        if addStatus == errSecDuplicateItem {
            let retryStatus = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
            if retryStatus == errSecSuccess {
                return
            }
            throw mapStatus(retryStatus)
        }
        throw mapStatus(addStatus)
    }

    public func delete(name: String) throws {
        writeLock.lock()
        defer { writeLock.unlock() }

        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: name,
        ]
        let status = SecItemDelete(query as CFDictionary)
        if status != errSecSuccess && status != errSecItemNotFound {
            throw mapStatus(status)
        }
    }

    private func mapStatus(_ status: OSStatus) -> KeychainError {
        if status == errSecMissingEntitlement || status == errSecNotAvailable {
            return .Unavailable(message: "Keychain unavailable (OSStatus \(status))")
        }
        if status == errSecInteractionNotAllowed {
            return .Failed(message: "Keychain is locked until the device is unlocked")
        }
        return .Failed(message: "Keychain returned OSStatus \(status)")
    }
}

/// Thread-safe in-memory [`KeychainStore`] for deterministic unit tests and previews.
public final class InMemoryKeychainStore: KeychainStore, @unchecked Sendable {
    private let lock = NSLock()
    private var storage: [String: Data] = [:]

    public init() {}

    public func get(name: String) throws -> Data? {
        lock.lock()
        defer { lock.unlock() }
        return storage[name]
    }

    public func set(name: String, value: Data) throws {
        lock.lock()
        defer { lock.unlock() }
        storage[name] = value
    }

    public func delete(name: String) throws {
        lock.lock()
        defer { lock.unlock() }
        storage.removeValue(forKey: name)
    }
}

public extension PolarClient {
    /// Marks `url` as excluded from iCloud / iTunes backups (App Store Guideline 2.23 for offline media).
    @discardableResult
    static func excludeFromBackup(_ url: URL, fileManager: FileManager = .default) -> Bool {
        do {
            try fileManager.createDirectory(at: url, withIntermediateDirectories: true)
            var target = url.standardizedFileURL
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            try target.setResourceValues(values)
            return true
        } catch {
            return false
        }
    }

    /// Standard sandbox directories for the iOS/iPadOS/tvOS Polarity app.
    static func defaultPaths(fileManager: FileManager = .default) throws -> ClientPaths {
        let caches = try fileManager.url(
            for: .cachesDirectory,
            in: .userDomainMask,
            appropriateFor: nil,
            create: true
        )
        #if os(tvOS)
        // tvOS restricts writes to Library/Application Support on physical Apple TV hardware;
        // Library/Caches is the Apple-sanctioned writable sandbox directory (credentials stay in Keychain).
        let dataDir = caches.appendingPathComponent("PolarityData", isDirectory: true)
        let cacheDir = caches.appendingPathComponent("Polarity", isDirectory: true)
        let downloadsDir = caches.appendingPathComponent("PolarityDownloads", isDirectory: true)
        try fileManager.createDirectory(at: dataDir, withIntermediateDirectories: true)
        try fileManager.createDirectory(at: cacheDir, withIntermediateDirectories: true)
        try fileManager.createDirectory(at: downloadsDir, withIntermediateDirectories: true)
        #else
        let support = try fileManager.url(
            for: .applicationSupportDirectory,
            in: .userDomainMask,
            appropriateFor: nil,
            create: true
        )
        let dataDir = support.appendingPathComponent("Polarity", isDirectory: true)
        let cacheDir = caches.appendingPathComponent("Polarity", isDirectory: true)
        let downloadsDir = dataDir.appendingPathComponent("downloads", isDirectory: true)
        _ = excludeFromBackup(downloadsDir, fileManager: fileManager)
        #endif
        return ClientPaths(
            dataDir: dataDir.path,
            cacheDir: cacheDir.path,
            downloadsDir: downloadsDir.path
        )
    }

    /// Creates a [`PolarClient`] using the standard iOS sandbox paths and native Keychain vault.
    static func makeDefault(events: (any ClientEventSink)? = nil) throws -> PolarClient {
        let paths = try defaultPaths()
        return try PolarClient(paths: paths, secrets: KeychainSecretStore(), events: events)
    }
}
