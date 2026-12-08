import Foundation
import Observation
import UniformTypeIdentifiers

/// A local video file imported via iOS Files (`UIDocumentPickerViewController` / `.fileImporter`),
/// persisted via a security-scoped URL bookmark so it remains playable across app launches.
public struct LocalMediaFile: Identifiable, Codable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let fileSize: Int64?
    public let addedAt: Date
    public let bookmarkData: Data
    public let fallbackPath: String

    public init(
        id: String = UUID().uuidString,
        name: String,
        fileSize: Int64?,
        addedAt: Date = Date(),
        bookmarkData: Data,
        fallbackPath: String
    ) {
        self.id = id
        self.name = name
        self.fileSize = fileSize
        self.addedAt = addedAt
        self.bookmarkData = bookmarkData
        self.fallbackPath = fallbackPath
    }
}

/// Manages user-picked local video files (MKV, MP4, MOV, M4V, WebM, AVI) using iOS security-scoped bookmarks.
@Observable
@MainActor
public final class LocalFilesManager {
    public private(set) var files: [LocalMediaFile] = []
    public private(set) var lastImportError: String?

    private let defaults: UserDefaults
    private let storageKey: String

    public static var supportedVideoTypes: [UTType] {
        var types: [UTType] = [.movie, .video, .mpeg4Movie, .quickTimeMovie, .avi]
        for ext in ["mkv", "webm", "m4v", "ts"] {
            if let t = UTType(filenameExtension: ext), !types.contains(t) {
                types.append(t)
            }
        }
        return types
    }

    public init(defaults: UserDefaults = .standard, storageKey: String = "polarity.localFiles.v1") {
        self.defaults = defaults
        self.storageKey = storageKey
        load()
    }

    @discardableResult
    public func importURL(_ url: URL) -> LocalMediaFile? {
        importURLs([url]).first
    }

    @discardableResult
    public func importURLs(_ urls: [URL]) -> [LocalMediaFile] {
        lastImportError = nil
        var added: [LocalMediaFile] = []
        for url in urls {
            let scoped = url.startAccessingSecurityScopedResource()
            defer {
                if scoped { url.stopAccessingSecurityScopedResource() }
            }
            let bookmark = Self.makeBookmarkData(for: url)
            if bookmark.isEmpty && !FileManager.default.isReadableFile(atPath: url.standardizedFileURL.path) {
                lastImportError = PolarL10n.format(
                    "apple_library.localFileAccessError",
                    defaultValue: "Couldn't access \"%1$@\".",
                    url.lastPathComponent
                )
                continue
            }
            let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize).map(Int64.init)
            let defaultName = url.deletingPathExtension().lastPathComponent
            let canonicalPath = url.standardizedFileURL.path
            let existing = files.first {
                URL(fileURLWithPath: $0.fallbackPath).standardizedFileURL.path == canonicalPath
            }
            let resolvedName: String
            if let existing {
                let previousDefault = URL(fileURLWithPath: existing.fallbackPath)
                    .deletingPathExtension()
                    .lastPathComponent
                let wasCustomRenamed = !existing.name.isEmpty && existing.name != previousDefault
                if wasCustomRenamed {
                    resolvedName = existing.name
                } else {
                    resolvedName = defaultName.isEmpty ? url.lastPathComponent : defaultName
                }
            } else {
                resolvedName = defaultName.isEmpty ? url.lastPathComponent : defaultName
            }
            let entry = LocalMediaFile(
                id: existing?.id ?? UUID().uuidString,
                name: resolvedName,
                fileSize: size ?? existing?.fileSize,
                addedAt: existing?.addedAt ?? Date(),
                bookmarkData: bookmark.isEmpty ? (existing?.bookmarkData ?? Data()) : bookmark,
                fallbackPath: canonicalPath
            )
            files.removeAll {
                $0.id == entry.id || URL(fileURLWithPath: $0.fallbackPath).standardizedFileURL.path == canonicalPath
            }
            files.insert(entry, at: 0)
            added.append(entry)
        }
        persist()
        return added
    }

    /// Creates a durable iOS security-scoped bookmark using full options first (preserving iCloud Drive,
    /// SMB, and USB provider metadata) before falling back to `.minimalBookmark`.
    private static func makeBookmarkData(for url: URL) -> Data {
        if let standard = try? url.bookmarkData(
            options: [],
            includingResourceValuesForKeys: [.fileSizeKey, .nameKey],
            relativeTo: nil
        ) {
            return standard
        }
        if let minimal = try? url.bookmarkData(
            options: .minimalBookmark,
            includingResourceValuesForKeys: nil,
            relativeTo: nil
        ) {
            return minimal
        }
        return Data()
    }

    public func remove(id: String) {
        files.removeAll { $0.id == id }
        persist()
    }

    public func rename(id: String, to newName: String) {
        let trimmed = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let idx = files.firstIndex(where: { $0.id == id }) else { return }
        let old = files[idx]
        files[idx] = LocalMediaFile(
            id: old.id,
            name: trimmed,
            fileSize: old.fileSize,
            addedAt: old.addedAt,
            bookmarkData: old.bookmarkData,
            fallbackPath: old.fallbackPath
        )
        persist()
    }

    public func clearAll() {
        files = []
        lastImportError = nil
        defaults.removeObject(forKey: storageKey)
    }

    /// Resolves a persisted bookmark into a readable file URL and starts security-scoped access.
    /// Call the returned `stopAccess` closure once playback finishes.
    public func resolvePlayableURL(for file: LocalMediaFile) -> (url: URL, stopAccess: () -> Void)? {
        let fm = FileManager.default
        if !file.bookmarkData.isEmpty {
            var stale = false
            if let resolved = try? URL(
                resolvingBookmarkData: file.bookmarkData,
                options: [],
                relativeTo: nil,
                bookmarkDataIsStale: &stale
            ) {
                let accessed = resolved.startAccessingSecurityScopedResource()
                var isDir: ObjCBool = false
                let resolvedPath = resolved.standardizedFileURL.path
                let exists = fm.fileExists(atPath: resolvedPath, isDirectory: &isDir)
                let readable = exists && !isDir.boolValue && fm.isReadableFile(atPath: resolvedPath)
                if readable {
                    if stale {
                        let refreshed = Self.makeBookmarkData(for: resolved)
                        if !refreshed.isEmpty, let idx = files.firstIndex(where: { $0.id == file.id }) {
                            let current = files[idx]
                            let size = (try? resolved.resourceValues(forKeys: [.fileSizeKey]).fileSize).map(Int64.init)
                            files[idx] = LocalMediaFile(
                                id: current.id,
                                name: current.name,
                                fileSize: size ?? current.fileSize,
                                addedAt: current.addedAt,
                                bookmarkData: refreshed,
                                fallbackPath: resolvedPath
                            )
                            persist()
                        }
                    }
                    return (resolved, { if accessed { resolved.stopAccessingSecurityScopedResource() } })
                }
                if accessed {
                    resolved.stopAccessingSecurityScopedResource()
                }
            }
        }
        let fallback = URL(fileURLWithPath: file.fallbackPath)
        var isDir: ObjCBool = false
        guard fm.fileExists(atPath: fallback.path, isDirectory: &isDir),
              !isDir.boolValue,
              fm.isReadableFile(atPath: fallback.path)
        else { return nil }
        return (fallback, {})
    }

    private func load() {
        guard let data = defaults.data(forKey: storageKey),
              let decoded = try? JSONDecoder().decode([LocalMediaFile].self, from: data) else {
            files = []
            return
        }
        files = decoded
    }

    private func persist() {
        if let data = try? JSONEncoder().encode(files) {
            defaults.set(data, forKey: storageKey)
        }
    }
}
