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
        await loadResolved(urlString: urlString, maxPixelSize: maxPixelSize)
    }

    /// Loads an image with an optional pixel cap. Pass `nil` to preserve full native dimensions
    /// without downsampling (e.g., Seekr preview sprite sheets larger than 4096px where crop coordinates
    /// depend on native pixel geometry).
    public func load(urlString: String, maxPixelSize: CGFloat?) async -> UIImage? {
        let resolved: Int? = maxPixelSize.map { max(64, Int($0.rounded())) }
        return await loadResolved(urlString: urlString, maxPixelSize: resolved)
    }

    /// Loads an image at its exact native resolution with zero downsampling.
    public func loadFullResolution(urlString: String) async -> UIImage? {
        await loadResolved(urlString: urlString, maxPixelSize: nil)
    }

    private func loadResolved(urlString: String, maxPixelSize: Int?) async -> UIImage? {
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
                return Self.decode(data: data, maxPixelSize: maxPixelSize)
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

    /// Warm-loads a batch of upcoming artwork URLs in the background with bounded concurrency
    /// so shelves feel instantaneous without saturating network or image decoders.
    public func prefetch(urls: [String], maxPixelSize: Int = 420) {
        let pending = urls.filter { url in
            guard !url.isEmpty, missingCache.object(forKey: url as NSString) == nil else { return false }
            let key = Self.cacheKey(url, maxPixelSize: maxPixelSize)
            return cache.object(forKey: key as NSString) == nil && inFlight[key] == nil
        }
        guard !pending.isEmpty else { return }

        let maxConcurrent = 6
        Task(priority: .utility) {
            await withTaskGroup(of: Void.self) { group in
                var nextIndex = 0
                let initialCount = min(maxConcurrent, pending.count)
                for _ in 0..<initialCount {
                    let url = pending[nextIndex]
                    nextIndex += 1
                    group.addTask {
                        _ = await self.load(urlString: url, maxPixelSize: maxPixelSize)
                    }
                }
                while await group.next() != nil {
                    guard nextIndex < pending.count else { continue }
                    let url = pending[nextIndex]
                    nextIndex += 1
                    group.addTask {
                        _ = await self.load(urlString: url, maxPixelSize: maxPixelSize)
                    }
                }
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
        return cache.object(forKey: Self.cacheKey(urlString, maxPixelSize: nil) as NSString)
    }

    /// Synchronously checks whether a full-resolution (un-downsampled) image is already cached in memory.
    public nonisolated func cachedFullResolutionImageNow(for urlString: String) -> UIImage? {
        cache.object(forKey: Self.cacheKey(urlString, maxPixelSize: nil) as NSString)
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

    public func clearDiskCache() {
        session.configuration.urlCache?.removeAllCachedResponses()
    }

    public func clearAllCaches() {
        clearMemoryCache()
        clearDiskCache()
    }

    nonisolated static func cacheKey(_ urlString: String, maxPixelSize: Int) -> String {
        "\(maxPixelSize)|\(urlString)"
    }

    nonisolated static func cacheKey(_ urlString: String, maxPixelSize: Int?) -> String {
        if let maxPixelSize {
            return "\(maxPixelSize)|\(urlString)"
        }
        return "full|\(urlString)"
    }

    static func downsample(data: Data, maxPixelSize: Int) -> UIImage? {
        decode(data: data, maxPixelSize: maxPixelSize)
    }

    static func decode(data: Data, maxPixelSize: Int?) -> UIImage? {
        let sourceOptions: [CFString: Any] = [kCGImageSourceShouldCache: false]
        guard let source = CGImageSourceCreateWithData(data as CFData, sourceOptions as CFDictionary) else {
            return UIImage(data: data)
        }
        if let maxPixelSize {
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
        } else {
            let options: [CFString: Any] = [
                kCGImageSourceShouldCacheImmediately: true,
            ]
            guard let cgImage = CGImageSourceCreateImageAtIndex(source, 0, options as CFDictionary) else {
                return UIImage(data: data)
            }
            return UIImage(cgImage: cgImage)
        }
    }
}

/// Async artwork view backed by [`ImagePipeline`] with off-main-thread downsampling (or optional
/// full-resolution decoding when `maxPixelSize: nil`), automatic fallback URL loading, smooth
/// 180ms fade-in (disabled under Reduce Motion), and a subtle cinema fallback surface when artwork fails.
public struct PolarImage: View {
    private let primaryURL: String?
    private let fallbackURL: String?
    private let maxPixelSize: Int?
    private let contentMode: ContentMode
    private let placeholderIcon: String
    private let onResolvedURL: ((String?) -> Void)?

    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.drawerArtBox) private var drawerArtBox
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
        self.init(
            url: url,
            fallbackURL: fallbackURL,
            resolvedMaxPixelSize: maxPixelSize,
            contentMode: contentMode,
            placeholderIcon: placeholderIcon,
            onResolvedURL: onResolvedURL
        )
    }

    /// Creates an async artwork view with an optional pixel cap. Pass `maxPixelSize: nil` to decode
    /// at native resolution without downsampling (useful for sprite sheets or high-precision artwork).
    public init(
        url: String?,
        fallbackURL: String? = nil,
        maxPixelSize: CGFloat?,
        contentMode: ContentMode = .fill,
        placeholderIcon: String = "film",
        onResolvedURL: ((String?) -> Void)? = nil
    ) {
        self.init(
            url: url,
            fallbackURL: fallbackURL,
            resolvedMaxPixelSize: maxPixelSize.map { max(64, Int($0.rounded())) },
            contentMode: contentMode,
            placeholderIcon: placeholderIcon,
            onResolvedURL: onResolvedURL
        )
    }

    private init(
        url: String?,
        fallbackURL: String?,
        resolvedMaxPixelSize: Int?,
        contentMode: ContentMode,
        placeholderIcon: String,
        onResolvedURL: ((String?) -> Void)?
    ) {
        let cleanedPrimary = url.flatMap { $0.isEmpty ? nil : $0 }
        let cleanedFallback = fallbackURL.flatMap { $0.isEmpty || $0 == cleanedPrimary ? nil : $0 }
        self.primaryURL = cleanedPrimary
        self.fallbackURL = cleanedFallback
        self.maxPixelSize = resolvedMaxPixelSize
        self.contentMode = contentMode
        self.placeholderIcon = placeholderIcon
        self.onResolvedURL = onResolvedURL

        let initialCandidate: String? = {
            if let cleanedPrimary, !ImagePipeline.shared.isKnownMissing(cleanedPrimary) {
                return cleanedPrimary
            }
            return cleanedFallback ?? cleanedPrimary
        }()
        if let initialCandidate {
            let cached: UIImage?
            if let target = resolvedMaxPixelSize {
                let lookupSizes = [target, 640, 600, 520, 420].filter { $0 >= target }
                cached = ImagePipeline.shared.cachedImageNow(for: initialCandidate, sizes: lookupSizes)
            } else {
                cached = ImagePipeline.shared.cachedFullResolutionImageNow(for: initialCandidate)
            }
            if let cached {
                _image = State(initialValue: cached)
                _loadedURL = State(initialValue: initialCandidate)
            }
        }
    }

    private var candidateURLs: [String] {
        var result: [String] = []
        if let primaryURL { result.append(primaryURL) }
        if let fallbackURL { result.append(fallbackURL) }
        return result
    }

    private var taskKey: String {
        "\(primaryURL ?? "")|\(fallbackURL ?? "")|\(maxPixelSize.map(String.init) ?? "full")"
    }

    private func cachedNow(for url: String) -> UIImage? {
        if let target = maxPixelSize {
            let lookupSizes = [target, 1200, 640, 600, 520, 480, 420].filter { $0 >= target }
            return ImagePipeline.shared.cachedImageNow(for: url, sizes: lookupSizes)
        }
        return ImagePipeline.shared.cachedFullResolutionImageNow(for: url)
    }

    private var fallbackBackdrop: LinearGradient {
        if colorScheme == .light {
            LinearGradient(
                colors: [
                    Color(red: 0.925, green: 0.925, blue: 0.941),
                    Color(red: 0.875, green: 0.875, blue: 0.898),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
        } else {
            LinearGradient(
                colors: [
                    Color(red: 0.169, green: 0.169, blue: 0.169), // #2B2B2B
                    Color(red: 0.086, green: 0.086, blue: 0.086), // #161616
                ],
                startPoint: .top,
                endPoint: .bottom
            )
        }
    }

    public var body: some View {
        let isCurrentMatch = loadedURL != nil && (loadedURL == primaryURL || loadedURL == fallbackURL)
        let displayed = isCurrentMatch ? image : nil
        let _ = {
            if contentMode == .fill, let displayed, drawerArtBox?.artImage !== displayed {
                drawerArtBox?.artImage = displayed
            }
        }()
        PolarColors.surfaceElevated
            .overlay {
                if let displayed {
                    Image(uiImage: displayed)
                        .resizable()
                        .aspectRatio(contentMode: contentMode)
                        .transition(reduceMotion ? .identity : .opacity)
                } else if failed || candidateURLs.isEmpty {
                    ZStack {
                        fallbackBackdrop
                        Image(systemName: placeholderIcon)
                            .font(.polar(.title3, weight: .medium))
                            .foregroundStyle(PolarColors.inkTertiary)
                    }
                    .accessibilityHidden(true)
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

                if let cached = cachedNow(for: preferred) {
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
                    if let cached = cachedNow(for: candidate) {
                        guard !Task.isCancelled else { return }
                        image = cached
                        loadedURL = candidate
                        failed = false
                        onResolvedURL?(candidate)
                        return
                    }
                    let loaded: UIImage?
                    if let target = maxPixelSize {
                        loaded = await ImagePipeline.shared.load(urlString: candidate, maxPixelSize: target)
                    } else {
                        loaded = await ImagePipeline.shared.loadFullResolution(urlString: candidate)
                    }
                    if let loaded {
                        guard !Task.isCancelled else { return }
                        if reduceMotion {
                            image = loaded
                            loadedURL = candidate
                            failed = false
                        } else {
                            withAnimation(PolarMotion.imageFade) {
                                image = loaded
                                loadedURL = candidate
                                failed = false
                            }
                        }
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
