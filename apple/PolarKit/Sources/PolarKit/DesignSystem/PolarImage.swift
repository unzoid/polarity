import ImageIO
import SwiftUI
import UIKit

/// Off-main-thread image fetching, downsampling, and in-memory + disk caching pipeline so
/// dense poster grids and carousels scroll cleanly at 120Hz without decoding stalls.
public actor ImagePipeline {
    public static let shared = ImagePipeline()

    /// NSCache is thread-safe, so a synchronous peek (`cachedImageNow`) can read it from any thread.
    private nonisolated(unsafe) let cache: NSCache<NSString, UIImage>
    /// Tracks URLs that returned permanent HTTP 404/410 responses so fallback artwork renders immediately on reuse.
    private nonisolated(unsafe) let missingCache: NSCache<NSString, NSNumber>
    private let session: URLSession
    private var inFlight: [String: Task<UIImage?, Never>] = [:]

    public init(memoryCapacityMB: Int = 64, diskCapacityMB: Int = 256) {
        let cache = NSCache<NSString, UIImage>()
        cache.countLimit = 400
        cache.totalCostLimit = memoryCapacityMB * 1024 * 1024
        self.cache = cache

        let missing = NSCache<NSString, NSNumber>()
        missing.countLimit = 1000
        self.missingCache = missing

        let urlCache = URLCache(
            memoryCapacity: (memoryCapacityMB / 2) * 1024 * 1024,
            diskCapacity: diskCapacityMB * 1024 * 1024
        )
        let config = URLSessionConfiguration.default
        config.urlCache = urlCache
        config.requestCachePolicy = .returnCacheDataElseLoad
        config.timeoutIntervalForRequest = 15
        self.session = URLSession(configuration: config)
    }

    public func cachedImage(for urlString: String, maxPixelSize: Int) -> UIImage? {
        cache.object(forKey: Self.cacheKey(urlString, maxPixelSize: maxPixelSize) as NSString)
    }

    public func load(urlString: String, maxPixelSize: Int = 600) async -> UIImage? {
        let key = Self.cacheKey(urlString, maxPixelSize: maxPixelSize)
        if let hit = cache.object(forKey: key as NSString) {
            return hit
        }
        if missingCache.object(forKey: urlString as NSString) != nil {
            return nil
        }
        if let existing = inFlight[key] {
            return await existing.value
        }
        guard let url = URL(string: urlString), url.scheme == "https" || url.scheme == "http" else {
            return nil
        }

        let session = self.session
        let task = Task<UIImage?, Never> {
            do {
                let (data, response) = try await session.data(from: url)
                if let http = response as? HTTPURLResponse {
                    if http.statusCode == 404 || http.statusCode == 410 {
                        self.markMissing(urlString)
                        return nil
                    }
                    if !(200...299).contains(http.statusCode) {
                        return nil
                    }
                }
                return Self.downsample(data: data, maxPixelSize: maxPixelSize)
            } catch {
                return nil
            }
        }
        inFlight[key] = task
        let image = await task.value
        inFlight[key] = nil
        if let image {
            let cost = Int(image.size.width * image.size.height * image.scale * image.scale * 4)
            cache.setObject(image, forKey: key as NSString, cost: max(cost, 1))
        }
        return image
    }

    /// Warm-loads a batch of upcoming artwork URLs in the background so shelves feel instantaneous.
    public func prefetch(urls: [String], maxPixelSize: Int = 420) {
        for url in urls where !url.isEmpty {
            if missingCache.object(forKey: url as NSString) != nil { continue }
            let key = Self.cacheKey(url, maxPixelSize: maxPixelSize)
            if cache.object(forKey: key as NSString) != nil || inFlight[key] != nil { continue }
            Task(priority: .utility) {
                _ = await self.load(urlString: url, maxPixelSize: maxPixelSize)
            }
        }
    }

    /// The decoded picture for `urlString` at the first of `sizes` already in memory, read synchronously: the
    /// title drawer takes the poster a finger just tapped this way, so its first frame already shows it.
    public nonisolated func cachedImageNow(for urlString: String, sizes: [Int] = [640, 600, 520, 480, 420, 360, 340, 1200]) -> UIImage? {
        for size in sizes {
            if let hit = cache.object(forKey: Self.cacheKey(urlString, maxPixelSize: size) as NSString) {
                return hit
            }
        }
        return nil
    }

    private func markMissing(_ urlString: String) {
        missingCache.setObject(1, forKey: urlString as NSString)
    }

    public nonisolated func isKnownMissing(_ urlString: String) -> Bool {
        missingCache.object(forKey: urlString as NSString) != nil
    }

    public func clearMemoryCache() {
        cache.removeAllObjects()
        missingCache.removeAllObjects()
    }

    nonisolated static func cacheKey(_ urlString: String, maxPixelSize: Int) -> String {
        "\(maxPixelSize)|\(urlString)"
    }

    static func downsample(data: Data, maxPixelSize: Int) -> UIImage? {
        let sourceOptions: [CFString: Any] = [kCGImageSourceShouldCache: false]
        guard let source = CGImageSourceCreateWithData(data as CFData, sourceOptions as CFDictionary) else {
            return UIImage(data: data)
        }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: max(maxPixelSize, 64),
        ]
        guard let cgImage = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
            return UIImage(data: data)
        }
        return UIImage(cgImage: cgImage)
    }
}

/// Async artwork view backed by [`ImagePipeline`] with off-main-thread downsampling,
/// automatic fallback URL loading (e.g. Metahub 404 → AniList cover), and smooth fade-in.
public struct PolarImage: View {
    private let primaryURL: String?
    private let fallbackURL: String?
    private let maxPixelSize: Int
    private let contentMode: ContentMode
    private let placeholderIcon: String
    private let onResolvedURL: ((String?) -> Void)?

    @Environment(\.motionReduced) private var reduceMotion
    @State private var image: UIImage?
    @State private var loadedURL: String?
    @State private var failed = false

    public init(
        url: String?,
        fallbackURL: String? = nil,
        maxPixelSize: Int = 520,
        contentMode: ContentMode = .fill,
        placeholderIcon: String = "film",
        onResolvedURL: ((String?) -> Void)? = nil
    ) {
        let cleanedPrimary = url.flatMap { $0.isEmpty ? nil : $0 }
        let cleanedFallback = fallbackURL.flatMap { $0.isEmpty || $0 == cleanedPrimary ? nil : $0 }
        self.primaryURL = cleanedPrimary
        self.fallbackURL = cleanedFallback
        self.maxPixelSize = maxPixelSize
        self.contentMode = contentMode
        self.placeholderIcon = placeholderIcon
        self.onResolvedURL = onResolvedURL

        let initialCandidate: String? = {
            if let cleanedPrimary, !ImagePipeline.shared.isKnownMissing(cleanedPrimary) {
                return cleanedPrimary
            }
            return cleanedFallback ?? cleanedPrimary
        }()
        if let initialCandidate,
           let cached = ImagePipeline.shared.cachedImageNow(for: initialCandidate, sizes: [maxPixelSize, 640, 600, 520, 420]) {
            _image = State(initialValue: cached)
            _loadedURL = State(initialValue: initialCandidate)
        }
    }

    private var candidateURLs: [String] {
        var result: [String] = []
        if let primaryURL { result.append(primaryURL) }
        if let fallbackURL { result.append(fallbackURL) }
        return result
    }

    private var taskKey: String {
        "\(primaryURL ?? "")|\(fallbackURL ?? "")"
    }

    public var body: some View {
        let isCurrentMatch = loadedURL != nil && (loadedURL == primaryURL || loadedURL == fallbackURL)
        let displayed = isCurrentMatch ? image : nil
        PolarColors.surfaceElevated
            .overlay {
                if let displayed {
                    Image(uiImage: displayed)
                        .resizable()
                        .aspectRatio(contentMode: contentMode)
                        .transition(reduceMotion ? .identity : .opacity.animation(.easeOut(duration: 0.18)))
                } else if failed || candidateURLs.isEmpty {
                    Image(systemName: placeholderIcon)
                        .font(.polar(.title3))
                        .foregroundStyle(PolarColors.inkTertiary)
                } else {
                    PolarSkeleton(cornerRadius: 0)
                }
            }
            .clipped()
            .task(id: taskKey) {
                failed = false
                let urls = candidateURLs
                guard !urls.isEmpty else {
                    image = nil
                    loadedURL = nil
                    failed = true
                    onResolvedURL?(nil)
                    return
                }

                let preferred = urls.first { !ImagePipeline.shared.isKnownMissing($0) } ?? urls[0]
                if loadedURL == preferred, image != nil {
                    onResolvedURL?(preferred)
                    return
                }

                if let cached = ImagePipeline.shared.cachedImageNow(for: preferred, sizes: [maxPixelSize]) {
                    image = cached
                    loadedURL = preferred
                    onResolvedURL?(preferred)
                    return
                }

                // Clear stale artwork from a reused cell immediately before fetching the new URL.
                if loadedURL != primaryURL && loadedURL != fallbackURL {
                    image = nil
                    loadedURL = nil
                }

                for candidate in urls {
                    if ImagePipeline.shared.isKnownMissing(candidate) {
                        continue
                    }
                    if let cached = ImagePipeline.shared.cachedImageNow(for: candidate, sizes: [maxPixelSize]) {
                        guard !Task.isCancelled else { return }
                        image = cached
                        loadedURL = candidate
                        failed = false
                        onResolvedURL?(candidate)
                        return
                    }
                    if let loaded = await ImagePipeline.shared.load(urlString: candidate, maxPixelSize: maxPixelSize) {
                        guard !Task.isCancelled else { return }
                        image = loaded
                        loadedURL = candidate
                        failed = false
                        onResolvedURL?(candidate)
                        return
                    }
                    guard !Task.isCancelled else { return }
                }

                if !Task.isCancelled {
                    image = nil
                    loadedURL = nil
                    failed = true
                    onResolvedURL?(nil)
                }
            }
    }
}
