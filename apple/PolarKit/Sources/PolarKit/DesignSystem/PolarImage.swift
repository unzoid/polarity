import ImageIO
import SwiftUI
import UIKit

/// Off-main-thread image fetching, downsampling, and in-memory + disk caching pipeline so
/// dense poster grids and carousels scroll cleanly at 120Hz without decoding stalls.
public actor ImagePipeline {
    public static let shared = ImagePipeline()

    /// NSCache is thread-safe, so a synchronous peek (`cachedImageNow`) can read it from any thread.
    private nonisolated(unsafe) let cache: NSCache<NSString, UIImage>
    private let session: URLSession
    private var inFlight: [String: Task<UIImage?, Never>] = [:]

    public init(memoryCapacityMB: Int = 64, diskCapacityMB: Int = 256) {
        let cache = NSCache<NSString, UIImage>()
        cache.countLimit = 400
        cache.totalCostLimit = memoryCapacityMB * 1024 * 1024
        self.cache = cache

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
                if let http = response as? HTTPURLResponse, !(200...299).contains(http.statusCode) {
                    return nil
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

    public func clearMemoryCache() {
        cache.removeAllObjects()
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

/// Async artwork view backed by [`ImagePipeline`] with off-main-thread downsampling and smooth fade-in.
public struct PolarImage: View {
    private let urlString: String?
    private let maxPixelSize: Int
    private let contentMode: ContentMode

    @State private var image: UIImage?
    @State private var failed = false

    public init(
        url: String?,
        maxPixelSize: Int = 520,
        contentMode: ContentMode = .fill
    ) {
        self.urlString = url
        self.maxPixelSize = maxPixelSize
        self.contentMode = contentMode
    }

    public var body: some View {
        PolarColors.surfaceElevated
            .overlay {
                if let image {
                    Image(uiImage: image)
                        .resizable()
                        .aspectRatio(contentMode: contentMode)
                        .transition(.opacity.animation(.easeOut(duration: 0.18)))
                } else if failed || urlString == nil {
                    Image(systemName: "film")
                        .font(.polar(.title3))
                        .foregroundStyle(PolarColors.inkTertiary)
                } else {
                    PolarSkeleton(cornerRadius: 0)
                }
            }
            .clipped()
            .task(id: urlString) {
            failed = false
            guard let urlString, !urlString.isEmpty else {
                image = nil
                failed = true
                return
            }
            if let cached = await ImagePipeline.shared.cachedImage(for: urlString, maxPixelSize: maxPixelSize) {
                image = cached
                return
            }
            let loaded = await ImagePipeline.shared.load(urlString: urlString, maxPixelSize: maxPixelSize)
            if !Task.isCancelled {
                image = loaded
                failed = (loaded == nil)
            }
        }
    }
}
