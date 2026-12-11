import CoreImage
import ImageIO
import SwiftUI
import UIKit

/// Bounded-concurrency async gate limiting parallel off-actor image decodes (4–6 concurrent workers)
/// so dense scrolling grids saturate multi-core decoders cleanly without thrashing threads or memory.
private actor DecodePoolGate {
    private var available: Int
    private var waiters: [(id: UUID, continuation: CheckedContinuation<Bool, Never>)] = []

    init(limit: Int) {
        self.available = max(1, limit)
    }

    func acquire() async -> Bool {
        if Task.isCancelled { return false }
        if available > 0 {
            available -= 1
            return true
        }
        let waiterID = UUID()
        return await withTaskCancellationHandler {
            await self.waitForSlot(id: waiterID)
        } onCancel: {
            Task { await self.cancelWaiter(id: waiterID) }
        }
    }

    private func waitForSlot(id: UUID) async -> Bool {
        if Task.isCancelled { return false }
        if available > 0 {
            available -= 1
            return true
        }
        return await withCheckedContinuation { continuation in
            if Task.isCancelled {
                continuation.resume(returning: false)
                return
            }
            if available > 0 {
                available -= 1
                continuation.resume(returning: true)
            } else {
                waiters.append((id, continuation))
            }
        }
    }

    private func cancelWaiter(id: UUID) {
        if let idx = waiters.firstIndex(where: { $0.id == id }) {
            let waiter = waiters.remove(at: idx)
            waiter.continuation.resume(returning: false)
        }
    }

    func release() {
        if !waiters.isEmpty {
            let next = waiters.removeFirst()
            next.continuation.resume(returning: true)
        } else {
            available += 1
        }
    }
}

/// Off-main-thread image fetching, canonical-tier downsampling, bounded parallel decoding with
/// `preparingForDisplay()`, waiter-tracked fast-scroll cancellation, and memory + disk caching
/// so dense poster grids and carousels scroll cleanly at 120Hz without decoding stalls.
public actor ImagePipeline {
    public static let shared = ImagePipeline()

    /// Shared canonical pixel-size tiers so prefetch, poster/landscape cards, hero billboards,
    /// tint extraction, and logo contrast analysis reuse decoded bitmaps instead of duplicating fetches.
    public nonisolated static let canonicalSizes: [Int] = [320, 480, 640, 960, 1200, 1600]

    /// Maps an arbitrary requested pixel dimension into the nearest canonical cache tier.
    public nonisolated static func canonicalPixelSize(_ requested: Int) -> Int {
        for bucket in canonicalSizes where requested <= bucket {
            return bucket
        }
        return 1600
    }

    /// Scales the in-memory decoded bitmap budget with device RAM (`192MB` on >=6GB, `128MB` on >=4GB, `64MB` fallback).
    public nonisolated static var recommendedMemoryCapacityMB: Int {
        let gigabytes = ProcessInfo.processInfo.physicalMemory / (1024 * 1024 * 1024)
        if gigabytes >= 6 {
            return 192
        } else if gigabytes >= 4 {
            return 128
        }
        return 64
    }

    private struct InFlightEntry {
        let id: UUID
        let task: Task<UIImage?, Never>
        var waiters: Set<UUID>
    }

    private nonisolated static let decodeGate = DecodePoolGate(limit: 5)

    private nonisolated static let blurCIContext: CIContext = {
        var options: [CIContextOption: Any] = [
            .cacheIntermediates: false,
            .workingFormat: CIFormat.BGRA8,
        ]
        #if targetEnvironment(simulator)
        options[.useSoftwareRenderer] = true
        #endif
        return CIContext(options: options)
    }()

    /// `NSCache` is thread-safe, so synchronous peeks (`cachedImageNow`) can read it from any thread.
    private nonisolated(unsafe) let cache: NSCache<NSString, UIImage>
    /// Dedicated cache for off-main pre-blurred spoiler thumbnails.
    private nonisolated(unsafe) let blurredCache: NSCache<NSString, UIImage>
    /// Tracks URLs that returned permanent HTTP 404/410 responses so fallback artwork renders immediately on reuse.
    private nonisolated(unsafe) let missingCache: NSCache<NSString, NSNumber>
    private let session: URLSession
    private var inFlight: [String: InFlightEntry] = [:]
    private var inFlightBlurs: [String: Task<UIImage?, Never>] = [:]
    private var prefetchTasks: [UUID: Task<Void, Never>] = [:]
    private var fullResolutionPrefetchTasks: [UUID: Task<Void, Never>] = [:]

    public init(
        memoryCapacityMB: Int = ImagePipeline.recommendedMemoryCapacityMB,
        diskCapacityMB: Int = 256
    ) {
        let cache = NSCache<NSString, UIImage>()
        cache.countLimit = memoryCapacityMB >= 128 ? 800 : 400
        cache.totalCostLimit = memoryCapacityMB * 1024 * 1024
        self.cache = cache

        let blurred = NSCache<NSString, UIImage>()
        blurred.countLimit = 250
        blurred.totalCostLimit = 24 * 1024 * 1024
        self.blurredCache = blurred

        let missing = NSCache<NSString, NSNumber>()
        missing.countLimit = 1000
        self.missingCache = missing

        let urlCache = URLCache(
            memoryCapacity: min(memoryCapacityMB / 2, 48) * 1024 * 1024,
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
        await loadResolved(urlString: urlString, maxPixelSize: Self.canonicalPixelSize(maxPixelSize))
    }

    /// Loads an image with an optional pixel cap. Pass `nil` to preserve full native dimensions
    /// without downsampling (e.g., preview sprite sheets larger than 4096px where crop coordinates
    /// depend on native pixel geometry).
    public func load(urlString: String, maxPixelSize: CGFloat?) async -> UIImage? {
        let resolved: Int? = maxPixelSize.map { Self.canonicalPixelSize(max(64, Int($0.rounded()))) }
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
        if Task.isCancelled {
            return nil
        }

        let waiterID = UUID()
        let entryID: UUID
        let entryTask: Task<UIImage?, Never>

        if var existing = inFlight[key] {
            existing.waiters.insert(waiterID)
            inFlight[key] = existing
            entryID = existing.id
            entryTask = existing.task
        } else {
            guard let url = URL(string: urlString), url.scheme == "https" || url.scheme == "http" else {
                return nil
            }
            let newEntryID = UUID()
            let session = self.session
            let task = Task.detached(priority: .userInitiated) { [session, url, urlString, maxPixelSize, key, newEntryID] () -> UIImage? in
                let decodedImage: UIImage?
                do {
                    let (data, response) = try await session.data(from: url)
                    if Task.isCancelled {
                        decodedImage = nil
                    } else if let http = response as? HTTPURLResponse {
                        if http.statusCode == 404 || http.statusCode == 410 {
                            await self.markMissing(urlString)
                            decodedImage = nil
                        } else if (200...299).contains(http.statusCode) {
                            decodedImage = await Self.decodeOffActor(data: data, maxPixelSize: maxPixelSize)
                        } else {
                            decodedImage = nil
                        }
                    } else {
                        decodedImage = await Self.decodeOffActor(data: data, maxPixelSize: maxPixelSize)
                    }
                } catch {
                    decodedImage = nil
                }
                if let decodedImage, !Task.isCancelled {
                    self.storeCachedImage(decodedImage, forKey: key)
                }
                await self.finishInFlight(key: key, entryID: newEntryID)
                return decodedImage
            }
            inFlight[key] = InFlightEntry(id: newEntryID, task: task, waiters: [waiterID])
            entryID = newEntryID
            entryTask = task
        }

        let image = await withTaskCancellationHandler {
            await entryTask.value
        } onCancel: {
            Task {
                await self.releaseWaiter(key: key, entryID: entryID, waiterID: waiterID)
            }
        }
        releaseWaiter(key: key, entryID: entryID, waiterID: waiterID)
        return Task.isCancelled ? nil : image
    }

    private func releaseWaiter(key: String, entryID: UUID, waiterID: UUID) {
        guard var entry = inFlight[key], entry.id == entryID else { return }
        entry.waiters.remove(waiterID)
        if entry.waiters.isEmpty {
            inFlight.removeValue(forKey: key)
            entry.task.cancel()
        } else {
            inFlight[key] = entry
        }
    }

    private func finishInFlight(key: String, entryID: UUID) {
        if inFlight[key]?.id == entryID {
            inFlight.removeValue(forKey: key)
        }
    }

    private nonisolated func storeCachedImage(_ image: UIImage, forKey key: String) {
        cache.setObject(image, forKey: key as NSString, cost: Self.bitmapCost(of: image))
    }

    private nonisolated static func bitmapCost(of image: UIImage) -> Int {
        let pixelW = image.cgImage?.width ?? Int((image.size.width * image.scale).rounded())
        let pixelH = image.cgImage?.height ?? Int((image.size.height * image.scale).rounded())
        return max(pixelW * pixelH * 4, 1)
    }

    /// Warm-loads a batch of upcoming artwork URLs in the background with bounded concurrency
    /// so shelves feel instantaneous without saturating network or image decoders.
    public func prefetch(urls: [String], maxPixelSize: Int = 480) {
        prefetchResolved(urls: urls, maxPixelSize: Self.canonicalPixelSize(maxPixelSize), replaceExisting: false)
    }

    /// Warm-loads a batch of full-resolution (un-downsampled) image URLs in the background
    /// under the `"full|<url>"` cache key matching `cachedFullResolutionImageNow` / `loadFullResolution`
    /// (e.g. seek-preview sprite sheets whose crop coordinates depend on native pixel geometry).
    /// Cancels prior full-resolution prefetch batches by default so switching media frees bandwidth immediately.
    public func prefetchFullResolution(urls: [String], replaceExisting: Bool = true) {
        prefetchResolved(urls: urls, maxPixelSize: nil, replaceExisting: replaceExisting)
    }

    /// Cancels all tracked full-resolution prefetch batches (e.g. seek-preview sprite sheets from a prior item)
    /// without cancelling actively awaited on-screen image loads.
    public func cancelFullResolutionPrefetches() {
        for task in fullResolutionPrefetchTasks.values {
            task.cancel()
        }
        fullResolutionPrefetchTasks.removeAll()
    }

    private func cancelAllPrefetches() {
        for task in prefetchTasks.values {
            task.cancel()
        }
        prefetchTasks.removeAll()
        cancelFullResolutionPrefetches()
    }

    private func finishPrefetchTask(id: UUID, isFullResolution: Bool) {
        if isFullResolution {
            fullResolutionPrefetchTasks.removeValue(forKey: id)
        } else {
            prefetchTasks.removeValue(forKey: id)
        }
    }

    private func prefetchResolved(urls: [String], maxPixelSize: Int?, replaceExisting: Bool) {
        let isFullRes = maxPixelSize == nil
        if isFullRes && replaceExisting {
            cancelFullResolutionPrefetches()
        }

        var seen: Set<String> = []
        let pending = urls.filter { url in
            guard !url.isEmpty, seen.insert(url).inserted else { return false }
            guard let parsed = URL(string: url), parsed.scheme == "https" || parsed.scheme == "http" else { return false }
            guard missingCache.object(forKey: url as NSString) == nil else { return false }
            let key = Self.cacheKey(url, maxPixelSize: maxPixelSize)
            return cache.object(forKey: key as NSString) == nil && inFlight[key] == nil
        }
        guard !pending.isEmpty else { return }

        let taskID = UUID()
        let maxConcurrent = isFullRes ? 2 : 6
        let task = Task(priority: .utility) { [weak self] in
            await withTaskGroup(of: Void.self) { group in
                var nextIndex = 0
                let initialCount = min(maxConcurrent, pending.count)
                for _ in 0..<initialCount {
                    guard !Task.isCancelled else { break }
                    let url = pending[nextIndex]
                    nextIndex += 1
                    group.addTask { [weak self] in
                        guard !Task.isCancelled, let self else { return }
                        if let maxPixelSize {
                            _ = await self.load(urlString: url, maxPixelSize: maxPixelSize)
                        } else {
                            _ = await self.loadFullResolution(urlString: url)
                        }
                    }
                }
                while await group.next() != nil {
                    guard !Task.isCancelled, nextIndex < pending.count else { continue }
                    let url = pending[nextIndex]
                    nextIndex += 1
                    group.addTask { [weak self] in
                        guard !Task.isCancelled, let self else { return }
                        if let maxPixelSize {
                            _ = await self.load(urlString: url, maxPixelSize: maxPixelSize)
                        } else {
                            _ = await self.loadFullResolution(urlString: url)
                        }
                    }
                }
            }
            await self?.finishPrefetchTask(id: taskID, isFullResolution: isFullRes)
        }
        if isFullRes {
            fullResolutionPrefetchTasks[taskID] = task
        } else {
            prefetchTasks[taskID] = task
        }
    }

    /// The decoded picture for `urlString` at the first of `sizes` already in memory, read synchronously: the
    /// title drawer takes the poster a finger just tapped this way, so its first frame already shows it.
    public nonisolated func cachedImageNow(
        for urlString: String,
        sizes: [Int] = [640, 480, 960, 1200, 1600, 320]
    ) -> UIImage? {
        var lastBucket = -1
        for size in sizes {
            let bucket = Self.canonicalPixelSize(size)
            if bucket == lastBucket { continue }
            lastBucket = bucket
            if let hit = cache.object(forKey: Self.canonicalCacheKey(urlString, bucket: bucket) as NSString) {
                return hit
            }
        }
        return cache.object(forKey: Self.cacheKey(urlString, maxPixelSize: nil) as NSString)
    }

    /// Synchronously checks whether a full-resolution (un-downsampled) image is already cached in memory.
    public nonisolated func cachedFullResolutionImageNow(for urlString: String) -> UIImage? {
        cache.object(forKey: Self.cacheKey(urlString, maxPixelSize: nil) as NSString)
    }

    /// Synchronously checks whether a pre-blurred spoiler thumbnail is already cached in memory.
    public nonisolated func cachedBlurredImageNow(key: String, radius: CGFloat = 14) -> UIImage? {
        blurredCache.object(forKey: Self.blurCacheKey(key, radius: radius) as NSString)
    }

    /// Computes a pre-blurred GPU-ready copy of `image` once off the main thread and caches it
    /// in a dedicated `NSCache` so scrolling spoiler-blurred stills never execute live GPU blur passes.
    public func blurredImage(for image: UIImage, key: String, radius: CGFloat = 14) async -> UIImage? {
        let blurKey = Self.blurCacheKey(key, radius: radius)
        if let hit = blurredCache.object(forKey: blurKey as NSString) {
            return hit
        }
        if Task.isCancelled {
            return nil
        }
        if let existing = inFlightBlurs[blurKey] {
            return await existing.value
        }
        let task = Task.detached(priority: .userInitiated) { () -> UIImage? in
            guard await Self.decodeGate.acquire() else { return nil }
            let blurred: UIImage? = Task.isCancelled ? nil : Self.makeBlurredImage(from: image, radius: radius)
            await Self.decodeGate.release()
            return blurred
        }
        inFlightBlurs[blurKey] = task
        let result = await task.value
        if inFlightBlurs[blurKey] == task {
            inFlightBlurs.removeValue(forKey: blurKey)
        }
        if let result {
            blurredCache.setObject(result, forKey: blurKey as NSString, cost: Self.bitmapCost(of: result))
        }
        return result
    }

    private func markMissing(_ urlString: String) {
        missingCache.setObject(1, forKey: urlString as NSString)
    }

    public nonisolated func isKnownMissing(_ urlString: String) -> Bool {
        missingCache.object(forKey: urlString as NSString) != nil
    }

    public func clearMemoryCache() {
        cancelAllPrefetches()
        cache.removeAllObjects()
        blurredCache.removeAllObjects()
        missingCache.removeAllObjects()
    }

    public func clearDiskCache() {
        session.configuration.urlCache?.removeAllCachedResponses()
    }

    public func clearAllCaches() {
        clearMemoryCache()
        clearDiskCache()
    }

    private nonisolated static func canonicalCacheKey(_ urlString: String, bucket: Int) -> String {
        "\(bucket)|\(urlString)"
    }

    private nonisolated static func blurCacheKey(_ key: String, radius: CGFloat) -> String {
        let roundedRadius = Int((radius * 10).rounded())
        return "blur|\(roundedRadius)|\(key)"
    }

    nonisolated static func cacheKey(_ urlString: String, maxPixelSize: Int) -> String {
        canonicalCacheKey(urlString, bucket: canonicalPixelSize(maxPixelSize))
    }

    nonisolated static func cacheKey(_ urlString: String, maxPixelSize: Int?) -> String {
        if let maxPixelSize {
            return canonicalCacheKey(urlString, bucket: canonicalPixelSize(maxPixelSize))
        }
        return "full|\(urlString)"
    }

    nonisolated static func downsample(data: Data, maxPixelSize: Int) -> UIImage? {
        decode(data: data, maxPixelSize: canonicalPixelSize(maxPixelSize))
    }

    private nonisolated static func decodeOffActor(data: Data, maxPixelSize: Int?) async -> UIImage? {
        guard await decodeGate.acquire() else { return nil }
        let decoded: UIImage? = Task.isCancelled ? nil : Self.decode(data: data, maxPixelSize: maxPixelSize)
        await decodeGate.release()
        return decoded
    }

    nonisolated static func decode(data: Data, maxPixelSize: Int?) -> UIImage? {
        let sourceOptions: [CFString: Any] = [kCGImageSourceShouldCache: false]
        guard let source = CGImageSourceCreateWithData(data as CFData, sourceOptions as CFDictionary) else {
            let fallback = UIImage(data: data)
            return maxPixelSize != nil ? prepareForDisplay(fallback) : fallback
        }
        let rawImage: UIImage?
        if let maxPixelSize {
            let options: [CFString: Any] = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceShouldCacheImmediately: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: max(maxPixelSize, 64),
            ]
            if let cgImage = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) {
                rawImage = UIImage(cgImage: cgImage)
            } else {
                rawImage = UIImage(data: data)
            }
            return prepareForDisplay(rawImage)
        } else {
            // Full-resolution images (e.g. seek-preview sprite sheets) are cropped into small tiles
            // rather than uploaded whole to the GPU; skipping `preparingForDisplay()` avoids doubling
            // 50-90MB allocations and triggering `NSCache` eviction loops.
            let options: [CFString: Any] = [
                kCGImageSourceShouldCacheImmediately: true,
            ]
            if let cgImage = CGImageSourceCreateImageAtIndex(source, 0, options as CFDictionary) {
                rawImage = UIImage(cgImage: cgImage)
            } else {
                rawImage = UIImage(data: data)
            }
            return rawImage
        }
    }

    private nonisolated static func prepareForDisplay(_ image: UIImage?) -> UIImage? {
        guard let image else { return nil }
        #if canImport(UIKit)
        return image.preparingForDisplay() ?? image
        #else
        return image
        #endif
    }

    private nonisolated static func makeBlurredImage(from image: UIImage, radius: CGFloat) -> UIImage? {
        guard radius > 0 else { return image }
        guard let cg = image.cgImage else { return image }
        let srcW = CGFloat(cg.width)
        let srcH = CGFloat(cg.height)
        guard srcW > 0, srcH > 0 else { return image }

        // Downscale into a compact working buffer before Gaussian blur: preserves exact heavy
        // spoiler-blur appearance with clamped edges while keeping off-main work sub-millisecond.
        let maxWorkDim: CGFloat = 180
        let scale = min(1.0, maxWorkDim / max(srcW, srcH))
        let workW = max(1, Int((srcW * scale).rounded()))
        let workH = max(1, Int((srcH * scale).rounded()))

        let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
        guard let ctx = CGContext(
            data: nil,
            width: workW,
            height: workH,
            bitsPerComponent: 8,
            bytesPerRow: 0,
            space: colorSpace,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        ) else {
            return image
        }
        ctx.interpolationQuality = .medium
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: workW, height: workH))
        guard let smallCG = ctx.makeImage() else { return image }

        let input = CIImage(cgImage: smallCG)
        let sigma = max(1.0, Double(radius) * 0.6)
        let blurred = input
            .clampedToExtent()
            .applyingGaussianBlur(sigma: sigma)
            .cropped(to: input.extent)
        guard let outCG = blurCIContext.createCGImage(blurred, from: input.extent) else {
            return image
        }
        return prepareForDisplay(UIImage(cgImage: outCG))
    }
}

/// Async artwork view backed by [`ImagePipeline`] with off-main-thread downsampling (or optional
/// full-resolution decoding when `maxPixelSize: nil`), optional off-main cached spoiler blurring,
/// automatic fallback URL loading, smooth 180ms fade-in (disabled under Reduce Motion), and a
/// subtle cinema fallback surface when artwork fails.
public struct PolarImage: View {
    public var spoilerBlur: Bool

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
    @State private var isLoadedBlurred = false
    @State private var failed = false

    public init(
        url: String?,
        fallbackURL: String? = nil,
        maxPixelSize: Int = 520,
        contentMode: ContentMode = .fill,
        placeholderIcon: String = "film",
        spoilerBlur: Bool = false,
        onResolvedURL: ((String?) -> Void)? = nil
    ) {
        self.init(
            url: url,
            fallbackURL: fallbackURL,
            resolvedMaxPixelSize: ImagePipeline.canonicalPixelSize(maxPixelSize),
            contentMode: contentMode,
            placeholderIcon: placeholderIcon,
            spoilerBlur: spoilerBlur,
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
        spoilerBlur: Bool = false,
        onResolvedURL: ((String?) -> Void)? = nil
    ) {
        self.init(
            url: url,
            fallbackURL: fallbackURL,
            resolvedMaxPixelSize: maxPixelSize.map { ImagePipeline.canonicalPixelSize(max(64, Int($0.rounded()))) },
            contentMode: contentMode,
            placeholderIcon: placeholderIcon,
            spoilerBlur: spoilerBlur,
            onResolvedURL: onResolvedURL
        )
    }

    private init(
        url: String?,
        fallbackURL: String?,
        resolvedMaxPixelSize: Int?,
        contentMode: ContentMode,
        placeholderIcon: String,
        spoilerBlur: Bool,
        onResolvedURL: ((String?) -> Void)?
    ) {
        let cleanedPrimary = url.flatMap { $0.isEmpty ? nil : $0 }
        let cleanedFallback = fallbackURL.flatMap { $0.isEmpty || $0 == cleanedPrimary ? nil : $0 }
        self.primaryURL = cleanedPrimary
        self.fallbackURL = cleanedFallback
        self.maxPixelSize = resolvedMaxPixelSize
        self.contentMode = contentMode
        self.placeholderIcon = placeholderIcon
        self.spoilerBlur = spoilerBlur
        self.onResolvedURL = onResolvedURL

        let initialCandidate: String? = {
            if let cleanedPrimary, !ImagePipeline.shared.isKnownMissing(cleanedPrimary) {
                return cleanedPrimary
            }
            return cleanedFallback ?? cleanedPrimary
        }()
        if let initialCandidate {
            if spoilerBlur {
                if let cachedBlurred = ImagePipeline.shared.cachedBlurredImageNow(key: initialCandidate) {
                    _image = State(initialValue: cachedBlurred)
                    _loadedURL = State(initialValue: initialCandidate)
                    _isLoadedBlurred = State(initialValue: true)
                }
            } else if let cached = Self.cachedImageNow(for: initialCandidate, maxPixelSize: resolvedMaxPixelSize) {
                _image = State(initialValue: cached)
                _loadedURL = State(initialValue: initialCandidate)
                _isLoadedBlurred = State(initialValue: false)
            }
        }
    }

    private static func lookupSizes(for target: Int) -> [Int] {
        let canonical = ImagePipeline.canonicalPixelSize(target)
        var sizes: [Int] = [canonical]
        for bucket in ImagePipeline.canonicalSizes where bucket > canonical {
            sizes.append(bucket)
        }
        return sizes
    }

    private static func cachedImageNow(for url: String, maxPixelSize: Int?) -> UIImage? {
        if let target = maxPixelSize {
            return ImagePipeline.shared.cachedImageNow(for: url, sizes: lookupSizes(for: target))
        }
        return ImagePipeline.shared.cachedFullResolutionImageNow(for: url)
    }

    private var candidateURLs: [String] {
        var result: [String] = []
        if let primaryURL { result.append(primaryURL) }
        if let fallbackURL { result.append(fallbackURL) }
        return result
    }

    private var taskKey: String {
        "\(primaryURL ?? "")|\(fallbackURL ?? "")|\(maxPixelSize.map(String.init) ?? "full")|\(spoilerBlur ? 1 : 0)"
    }

    private func cachedNow(for url: String) -> UIImage? {
        Self.cachedImageNow(for: url, maxPixelSize: maxPixelSize)
    }

    private func syncDrawerArtImage(_ displayed: UIImage?) {
        guard contentMode == .fill, let displayed, drawerArtBox?.artImage !== displayed else { return }
        drawerArtBox?.artImage = displayed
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
        let isCurrentMatch = loadedURL != nil
            && (loadedURL == primaryURL || loadedURL == fallbackURL)
            && (!spoilerBlur || isLoadedBlurred)
        let displayed = isCurrentMatch ? image : nil
        let isLoadingSkeleton = displayed == nil && !failed && !candidateURLs.isEmpty

        (isLoadingSkeleton ? PolarColors.surfaceSunk : PolarColors.surfaceElevated)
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
            .onAppear {
                syncDrawerArtImage(displayed)
            }
            .onChange(of: loadedURL) { _, _ in
                syncDrawerArtImage(displayed)
            }
            .onChange(of: isLoadedBlurred) { _, _ in
                syncDrawerArtImage(displayed)
            }
            .task(id: taskKey) {
                failed = false
                let urls = candidateURLs
                guard !urls.isEmpty else {
                    image = nil
                    loadedURL = nil
                    isLoadedBlurred = false
                    failed = true
                    onResolvedURL?(nil)
                    return
                }

                let preferred = urls.first { !ImagePipeline.shared.isKnownMissing($0) } ?? urls[0]
                if loadedURL == preferred, image != nil, isLoadedBlurred == spoilerBlur {
                    syncDrawerArtImage(image)
                    onResolvedURL?(preferred)
                    return
                }

                if spoilerBlur {
                    if let cachedBlurred = ImagePipeline.shared.cachedBlurredImageNow(key: preferred) {
                        image = cachedBlurred
                        loadedURL = preferred
                        isLoadedBlurred = true
                        syncDrawerArtImage(cachedBlurred)
                        onResolvedURL?(preferred)
                        return
                    }
                } else if let cached = cachedNow(for: preferred) {
                    let wasSameBlurred = loadedURL == preferred && isLoadedBlurred
                    if wasSameBlurred && !reduceMotion {
                        withAnimation(PolarMotion.imageFade) {
                            image = cached
                            loadedURL = preferred
                            isLoadedBlurred = false
                        }
                    } else {
                        image = cached
                        loadedURL = preferred
                        isLoadedBlurred = false
                    }
                    syncDrawerArtImage(cached)
                    onResolvedURL?(preferred)
                    return
                }

                // Clear stale artwork from a reused cell immediately before fetching the new URL.
                if (loadedURL != primaryURL && loadedURL != fallbackURL) || (spoilerBlur && !isLoadedBlurred) {
                    image = nil
                    loadedURL = nil
                    isLoadedBlurred = false
                }

                for candidate in urls {
                    if ImagePipeline.shared.isKnownMissing(candidate) {
                        continue
                    }

                    if spoilerBlur, let cachedBlurred = ImagePipeline.shared.cachedBlurredImageNow(key: candidate) {
                        guard !Task.isCancelled else { return }
                        image = cachedBlurred
                        loadedURL = candidate
                        isLoadedBlurred = true
                        failed = false
                        syncDrawerArtImage(cachedBlurred)
                        onResolvedURL?(candidate)
                        return
                    }

                    let rawImage: UIImage?
                    let wasMemoryHit: Bool
                    if let cached = cachedNow(for: candidate) {
                        rawImage = cached
                        wasMemoryHit = true
                    } else if let target = maxPixelSize {
                        rawImage = await ImagePipeline.shared.load(urlString: candidate, maxPixelSize: target)
                        wasMemoryHit = false
                    } else {
                        rawImage = await ImagePipeline.shared.loadFullResolution(urlString: candidate)
                        wasMemoryHit = false
                    }
                    guard !Task.isCancelled else { return }

                    if let rawImage {
                        let finalImage: UIImage
                        if spoilerBlur {
                            guard let blurred = await ImagePipeline.shared.blurredImage(for: rawImage, key: candidate) else {
                                guard !Task.isCancelled else { return }
                                continue
                            }
                            guard !Task.isCancelled else { return }
                            finalImage = blurred
                        } else {
                            finalImage = rawImage
                        }

                        let shouldFade = !reduceMotion && (!wasMemoryHit || spoilerBlur)
                        if shouldFade {
                            withAnimation(PolarMotion.imageFade) {
                                image = finalImage
                                loadedURL = candidate
                                isLoadedBlurred = spoilerBlur
                                failed = false
                            }
                        } else {
                            image = finalImage
                            loadedURL = candidate
                            isLoadedBlurred = spoilerBlur
                            failed = false
                        }
                        syncDrawerArtImage(finalImage)
                        onResolvedURL?(candidate)
                        return
                    }
                    guard !Task.isCancelled else { return }
                }

                if !Task.isCancelled {
                    image = nil
                    loadedURL = nil
                    isLoadedBlurred = false
                    failed = true
                    onResolvedURL?(nil)
                }
            }
    }
}
