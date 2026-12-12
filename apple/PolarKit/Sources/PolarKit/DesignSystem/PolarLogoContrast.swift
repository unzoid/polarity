import CoreGraphics
import Foundation
import SwiftUI
import UIKit

/// How a title logo should be rendered over its backdrop (`src/lib/ui/logoContrast.ts`).
public enum PolarLogoLook: String, Equatable, Sendable {
    case asIs
    case silhouette
    case silhouetteDark
    case haloLight
    case haloDark
}

/// Where a logo sits over its backdrop and how much page scrim blends over that region.
public struct PolarLogoSpot: Equatable, Sendable {
    public let x0: Double
    public let y0: Double
    public let x1: Double
    public let y1: Double
    public let scrim: Double
    public let onPage: Bool

    public init(x0: Double, y0: Double, x1: Double, y1: Double, scrim: Double, onPage: Bool = false) {
        self.x0 = x0
        self.y0 = y0
        self.x1 = x1
        self.y1 = y1
        self.scrim = scrim
        self.onPage = onPage
    }

    /// Left-aligned hero logo (desktop/iPad billboard).
    public static let hero = PolarLogoSpot(x0: 0.03, y0: 0.45, x1: 0.40, y1: 0.80, scrim: 0.50, onPage: false)
    /// Centered hero logo on portrait iPhone hero cards (`x: 0.08...0.92, y: 0.55...0.85`).
    public static let heroCentered = PolarLogoSpot(x0: 0.08, y0: 0.55, x1: 0.92, y1: 0.85, scrim: 0.52, onPage: false)
    public static let detail = PolarLogoSpot(x0: 0.03, y0: 0.40, x1: 0.40, y1: 0.75, scrim: 0.70, onPage: true)
    public static let detailDark = PolarLogoSpot(x0: 0.03, y0: 0.40, x1: 0.40, y1: 0.75, scrim: 0.70, onPage: false)
    public static let landscapeCard = PolarLogoSpot(x0: 0.04, y0: 0.55, x1: 0.72, y1: 0.92, scrim: 0.65, onPage: false)
    public static let posterCard = PolarLogoSpot(x0: 0.08, y0: 0.62, x1: 0.92, y1: 0.96, scrim: 0.72, onPage: false)
}

/// Pure WCAG contrast & logo-shape analyzer mirroring `src/lib/ui/logoContrast.ts`.
public enum PolarLogoContrast {
    public static let logoContrastThreshold: Double = 3.0
    public static let logoAspectThreshold: Double = 1.2
    public static let logoClearShareThreshold: Double = 0.25

    private static let legibleShareThreshold: Double = 0.40
    private static let singleInkShareThreshold: Double = 0.85
    private static let singleInkBand: Double = 0.15
    private static let colourfulShareThreshold: Double = 0.10

    private static let darkScrimChannel: Double = 10.0
    private static let lightScrimChannel: Double = 244.0

    public static let darkPageLuminance: Double = luminance(r: 10, g: 10, b: 10)
    public static let lightPageLuminance: Double = luminance(r: 244, g: 244, b: 246)

    /// Precomputed sRGB -> linear LUT for 8-bit channels.
    private static let srgbLinear: [Double] = (0..<256).map { c in
        let v = Double(c) / 255.0
        return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4)
    }

    public static func luminance(r: UInt8, g: UInt8, b: UInt8) -> Double {
        0.2126 * srgbLinear[Int(r)] + 0.7152 * srgbLinear[Int(g)] + 0.0722 * srgbLinear[Int(b)]
    }

    public static func contrast(_ a: Double, _ b: Double) -> Double {
        (max(a, b) + 0.05) / (min(a, b) + 0.05)
    }

    public struct InkMetrics: Sendable {
        public let luminances: [Double]
        public let weights: [Double]
        public let isSingleInk: Bool
        public let medianLuminance: Double
        public let clearShare: Double
    }

    /// Evaluates whether an image has logo proportions and surrounding transparency.
    public static func isLogoShaped(width: Int, height: Int, clearShare: Double?) -> Bool {
        guard height > 0 else { return false }
        let aspectOk = Double(width) >= logoAspectThreshold * Double(height)
        let clearOk = clearShare.map { $0 >= logoClearShareThreshold } ?? true
        return aspectOk && clearOk
    }

    /// Extracts ink luminance distribution & transparency from a downsampled `UIImage`.
    public static func measureInk(from image: UIImage) -> (metrics: InkMetrics, isShaped: Bool)? {
        guard let cg = image.cgImage else { return nil }
        let origW = cg.width
        let origH = cg.height
        guard origW > 0, origH > 0 else { return nil }

        let maxDim = 96
        let scale = min(1.0, Double(maxDim) / Double(max(origW, origH)))
        let w = max(1, Int((Double(origW) * scale).rounded()))
        let h = max(1, Int((Double(origH) * scale).rounded()))

        var pixels = [UInt8](repeating: 0, count: w * h * 4)
        let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
        guard let ctx = CGContext(
            data: &pixels,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: w * 4,
            space: colorSpace,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        ) else { return nil }

        ctx.interpolationQuality = .low
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))

        var lums: [Double] = []
        var weights: [Double] = []
        var lumHist = [Double](repeating: 0, count: 256)
        var lightHist = [Double](repeating: 0, count: 256)
        var totalWeight = 0.0
        var colourfulWeight = 0.0
        var clearPixels = 0
        let totalPixels = w * h

        var i = 0
        while i < pixels.count {
            let rawA = pixels[i + 3]
            if rawA < 128 {
                clearPixels += 1
                i += 4
                continue
            }
            // Un-premultiply RGB so dark anti-aliased edges don't skew ink luminance.
            let a = Double(rawA) / 255.0
            let r = UInt8(min(255, Int((Double(pixels[i]) / a).rounded())))
            let g = UInt8(min(255, Int((Double(pixels[i + 1]) / a).rounded())))
            let b = UInt8(min(255, Int((Double(pixels[i + 2]) / a).rounded())))
            i += 4

            let l = luminance(r: r, g: g, b: b)
            let li = (0.2126 * Double(r) + 0.7152 * Double(g) + 0.0722 * Double(b)) / 255.0
            lums.append(l)
            weights.append(a)
            lumHist[min(255, max(0, Int((l * 255.0 + 0.5))))] += a
            lightHist[min(255, max(0, Int((li * 255.0 + 0.5))))] += a
            totalWeight += a

            let hi = max(r, max(g, b))
            let lo = min(r, min(g, b))
            if Double(hi - lo) > 63.75 {
                colourfulWeight += a
            }
        }

        let clear = totalPixels > 0 ? Double(clearPixels) / Double(totalPixels) : 0
        let shaped = isLogoShaped(width: origW, height: origH, clearShare: clear)
        guard totalWeight > 0 else { return nil }

        let median = histogramMedian(lumHist, total: totalWeight)
        let mid = histogramMedian(lightHist, total: totalWeight)
        let loBin = max(0, Int(floor((mid - singleInkBand) * 255.0)))
        let hiBin = min(255, Int(ceil((mid + singleInkBand) * 255.0)))
        var near = 0.0
        for bin in loBin...hiBin {
            near += lightHist[bin]
        }
        let isSingle = (near / totalWeight >= singleInkShareThreshold) && (colourfulWeight / totalWeight <= colourfulShareThreshold)
        let metrics = InkMetrics(
            luminances: lums,
            weights: weights,
            isSingleInk: isSingle,
            medianLuminance: median,
            clearShare: clear
        )
        return (metrics, shaped)
    }

    /// Computes mean luminance of a backdrop spot under the page scrim.
    public static func measureBackdropLuminance(from image: UIImage, spot: PolarLogoSpot, lightPage: Bool) -> Double {
        guard let cg = image.cgImage else {
            return (spot.onPage && lightPage) ? lightPageLuminance : darkPageLuminance
        }
        let cw = cg.width
        let ch = cg.height
        let cropRect = CGRect(
            x: floor(Double(cw) * spot.x0),
            y: floor(Double(ch) * spot.y0),
            width: max(1, floor(Double(cw) * (spot.x1 - spot.x0))),
            height: max(1, floor(Double(ch) * (spot.y1 - spot.y0)))
        )
        let targetCG = cg.cropping(to: cropRect) ?? cg

        let w = 24
        let h = 16
        var pixels = [UInt8](repeating: 0, count: w * h * 4)
        let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
        guard let ctx = CGContext(
            data: &pixels,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: w * 4,
            space: colorSpace,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        ) else {
            return (spot.onPage && lightPage) ? lightPageLuminance : darkPageLuminance
        }
        ctx.interpolationQuality = .low
        ctx.draw(targetCG, in: CGRect(x: 0, y: 0, width: w, height: h))

        let level = (spot.onPage && lightPage) ? lightScrimChannel : darkScrimChannel
        let scrim = min(max(spot.scrim, 0), 1)
        var sum = 0.0
        var count = 0
        var i = 0
        while i < pixels.count {
            let r = UInt8(min(255, max(0, Int((Double(pixels[i]) * (1 - scrim) + level * scrim).rounded()))))
            let g = UInt8(min(255, max(0, Int((Double(pixels[i + 1]) * (1 - scrim) + level * scrim).rounded()))))
            let b = UInt8(min(255, max(0, Int((Double(pixels[i + 2]) * (1 - scrim) + level * scrim).rounded()))))
            sum += luminance(r: r, g: g, b: b)
            count += 1
            i += 4
        }
        return count > 0 ? sum / Double(count) : darkPageLuminance
    }

    public static func decideLook(ink: InkMetrics, behind: Double, lightPage: Bool) -> PolarLogoLook {
        var legible = 0.0
        var total = 0.0
        for idx in ink.luminances.indices {
            let w = ink.weights[idx]
            total += w
            if contrast(ink.luminances[idx], behind) >= logoContrastThreshold {
                legible += w
            }
        }
        if total > 0 && (legible / total) >= legibleShareThreshold {
            return .asIs
        }
        if ink.isSingleInk && contrast(1.0, behind) >= logoContrastThreshold {
            return .silhouette
        }
        if lightPage && ink.isSingleInk && contrast(darkPageLuminance, behind) >= logoContrastThreshold {
            return .silhouetteDark
        }
        if !lightPage {
            // On dark surfaces (Hero scrim, Title Sheet #000000), never muddy mid-tone logos
            // (e.g. orange/gold) with a dark halo — keep crisp as-is unless dark ink needs a light halo.
            return contrast(ink.medianLuminance, 0.0) >= 2.2 ? .asIs : .haloLight
        }
        return contrast(ink.medianLuminance, 0.0) > contrast(ink.medianLuminance, 1.0) ? .haloDark : .haloLight
    }

    private static func histogramMedian(_ hist: [Double], total: Double) -> Double {
        let half = total * 0.5
        var seen = 0.0
        for i in 0..<256 {
            seen += hist[i]
            if seen >= half { return Double(i) / 255.0 }
        }
        return 1.0
    }
}

private final class LogoAnalysisBox: Sendable {
    let value: PolarLogoAnalyzer.Result

    init(_ value: PolarLogoAnalyzer.Result) {
        self.value = value
    }
}

/// Actor-cached logo analyzer returning whether a logo is valid and how to draw it legibly.
public actor PolarLogoAnalyzer {
    public static let shared = PolarLogoAnalyzer()

    public struct Result: Equatable, Sendable {
        public let look: PolarLogoLook
        public let isLogoShaped: Bool
    }

    private nonisolated(unsafe) let cache: NSCache<NSString, LogoAnalysisBox>

    private init() {
        let cache = NSCache<NSString, LogoAnalysisBox>()
        cache.countLimit = 256
        self.cache = cache
    }

    public func analyze(
        logoURL: String,
        backdropURL: String?,
        spot: PolarLogoSpot,
        lightPage: Bool
    ) async -> Result? {
        await analyze(logoURL: logoURL, logoImage: nil, backdropURL: backdropURL, spot: spot, lightPage: lightPage)
    }

    /// Analyzes a logo's ink contrast against its backdrop spot, reusing already-cached canonical
    /// bitmaps off-main before triggering any network fetch.
    public func analyze(
        logoURL: String,
        logoImage: UIImage?,
        backdropURL: String?,
        spot: PolarLogoSpot,
        lightPage: Bool
    ) async -> Result? {
        let spotKey = "\(spot.x0),\(spot.y0),\(spot.x1),\(spot.y1),\(spot.scrim),\(spot.onPage)"
        let key = "\(logoURL)|\(backdropURL ?? "")|\(spotKey)|\(lightPage)"
        if let hit = cache.object(forKey: key as NSString) {
            return hit.value
        }

        let resolvedLogo: UIImage?
        if let logoImage {
            resolvedLogo = logoImage
        } else if let cachedLogo = ImagePipeline.shared.cachedImageNow(
            for: logoURL,
            sizes: ImagePipeline.canonicalSizes
        ) {
            resolvedLogo = cachedLogo
        } else {
            resolvedLogo = await ImagePipeline.shared.load(urlString: logoURL, maxPixelSize: 480)
        }
        guard let resolvedLogo else {
            return nil
        }

        let backdropImg: UIImage?
        if let backdropURL, !backdropURL.isEmpty {
            if let cachedBackdrop = ImagePipeline.shared.cachedImageNow(
                for: backdropURL,
                sizes: ImagePipeline.canonicalSizes
            ) {
                backdropImg = cachedBackdrop
            } else {
                backdropImg = await ImagePipeline.shared.load(urlString: backdropURL, maxPixelSize: 320)
            }
        } else {
            backdropImg = nil
        }

        let computed: Result? = await Task.detached(priority: .utility) {
            guard let measured = PolarLogoContrast.measureInk(from: resolvedLogo) else {
                return nil
            }
            let behind: Double
            if let backdropImg {
                behind = PolarLogoContrast.measureBackdropLuminance(
                    from: backdropImg,
                    spot: spot,
                    lightPage: lightPage
                )
            } else {
                behind = (spot.onPage && lightPage)
                    ? PolarLogoContrast.lightPageLuminance
                    : PolarLogoContrast.darkPageLuminance
            }
            let look = PolarLogoContrast.decideLook(ink: measured.metrics, behind: behind, lightPage: lightPage)
            return Result(look: look, isLogoShaped: measured.isShaped)
        }.value

        guard let computed else { return nil }
        cache.setObject(LogoAnalysisBox(computed), forKey: key as NSString)
        return computed
    }
}

/// Renders a title logo with automatic WCAG contrast adaptation (silhouette or soft halo).
/// Keeps the logo slot visually clear while a graphic logo URL is actively loading (avoiding
/// fallback-text overlap during the 180ms graphic logo fade-in), and displays fallback title
/// typography whenever no logo URL exists or loading/shape verification fails.
public struct PolarTitleLogo: View {
    private let logoURL: String?
    private let backdropURL: String?
    private let title: String
    private let spot: PolarLogoSpot
    private let maxHeight: CGFloat
    private let alignment: Alignment
    private let fallbackFont: Font?

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.motionReduced) private var reduceMotion
    @State private var logoImage: UIImage?
    @State private var loadedLogoURL: String?
    @State private var look: PolarLogoLook = .asIs
    @State private var useFallbackText = false
    @State private var failedLogoURL: String?

    public init(
        logoURL: String?,
        backdropURL: String? = nil,
        title: String,
        spot: PolarLogoSpot = .detail,
        maxHeight: CGFloat = 72,
        alignment: Alignment = .leading,
        fallbackFont: Font? = nil
    ) {
        self.logoURL = logoURL
        self.backdropURL = backdropURL
        self.title = title
        self.spot = spot
        self.maxHeight = maxHeight
        self.alignment = alignment
        self.fallbackFont = fallbackFont
        let cleaned = logoURL.flatMap { $0.isEmpty ? nil : $0 }
        if let cleaned,
           let cached = ImagePipeline.shared.cachedImageNow(for: cleaned, sizes: [640, 480, 960, 1200, 1600]) {
            _logoImage = State(initialValue: cached)
            _loadedLogoURL = State(initialValue: cleaned)
            _useFallbackText = State(initialValue: false)
        } else if let cleaned, ImagePipeline.shared.isKnownMissing(cleaned) {
            _useFallbackText = State(initialValue: true)
            _failedLogoURL = State(initialValue: cleaned)
        } else {
            _useFallbackText = State(initialValue: cleaned == nil)
        }
    }

    public var body: some View {
        let cleanedLogoURL = logoURL.flatMap { $0.isEmpty ? nil : $0 }
        let taskKey = "\(cleanedLogoURL ?? "")|\(backdropURL ?? "")|\(spot.x0),\(spot.y0),\(spot.x1),\(spot.y1),\(spot.onPage)|\(colorScheme == .light)"
        let showFallback = cleanedLogoURL == nil || (useFallbackText && failedLogoURL == cleanedLogoURL)

        Group {
            if let logoImage, let cleanedLogoURL, loadedLogoURL == cleanedLogoURL, !useFallbackText {
                styledLogo(logoImage)
                    .frame(maxHeight: maxHeight, alignment: alignment)
                    .transition(reduceMotion ? .identity : .opacity)
                    .accessibilityLabel(title)
            } else if showFallback {
                fallbackTitleView
                    .transition(
                        .asymmetric(
                            insertion: reduceMotion ? .identity : .opacity,
                            removal: .identity
                        )
                    )
            } else {
                // Keep the slot visually empty while the graphic logo URL is actively loading
                // while preserving layout height and accessibility to prevent text-over-logo overlap.
                fallbackTitleView
                    .hidden()
                    .accessibilityLabel(title)
            }
        }
        .task(id: taskKey) {
            guard let cleanedLogoURL else {
                logoImage = nil
                loadedLogoURL = nil
                failedLogoURL = nil
                useFallbackText = true
                return
            }
            if loadedLogoURL != cleanedLogoURL {
                if let cached = ImagePipeline.shared.cachedImageNow(for: cleanedLogoURL, sizes: [640, 480, 960, 1200, 1600]) {
                    logoImage = cached
                    loadedLogoURL = cleanedLogoURL
                } else {
                    logoImage = nil
                    loadedLogoURL = nil
                }
                look = .asIs
            }
            if failedLogoURL != cleanedLogoURL {
                useFallbackText = false
                failedLogoURL = nil
            }

            let loaded: UIImage?
            if let existing = logoImage, loadedLogoURL == cleanedLogoURL {
                loaded = existing
            } else {
                loaded = await ImagePipeline.shared.load(urlString: cleanedLogoURL, maxPixelSize: 640)
            }
            guard !Task.isCancelled else { return }
            guard let loaded else {
                let revealFallback = !reduceMotion
                if revealFallback {
                    withAnimation(PolarMotion.imageFade) {
                        logoImage = nil
                        loadedLogoURL = nil
                        failedLogoURL = cleanedLogoURL
                        useFallbackText = true
                    }
                } else {
                    logoImage = nil
                    loadedLogoURL = nil
                    failedLogoURL = cleanedLogoURL
                    useFallbackText = true
                }
                return
            }
            let lightPage = spot.onPage && colorScheme == .light
            let analysis = await PolarLogoAnalyzer.shared.analyze(
                logoURL: cleanedLogoURL,
                logoImage: loaded,
                backdropURL: backdropURL,
                spot: spot,
                lightPage: lightPage
            )
            guard !Task.isCancelled else { return }
            if let analysis, !analysis.isLogoShaped {
                let revealFallback = !reduceMotion
                if revealFallback {
                    withAnimation(PolarMotion.imageFade) {
                        logoImage = nil
                        loadedLogoURL = nil
                        failedLogoURL = cleanedLogoURL
                        useFallbackText = true
                    }
                } else {
                    logoImage = nil
                    loadedLogoURL = nil
                    failedLogoURL = cleanedLogoURL
                    useFallbackText = true
                }
            } else {
                let nextLook = analysis?.look ?? .asIs
                let animateSwap = (logoImage == nil || loadedLogoURL != cleanedLogoURL) && !reduceMotion
                if animateSwap {
                    withAnimation(PolarMotion.imageFade) {
                        look = nextLook
                        logoImage = loaded
                        loadedLogoURL = cleanedLogoURL
                        failedLogoURL = nil
                        useFallbackText = false
                    }
                } else {
                    look = nextLook
                    logoImage = loaded
                    loadedLogoURL = cleanedLogoURL
                    failedLogoURL = nil
                    useFallbackText = false
                }
            }
        }
    }

    @ViewBuilder
    private var fallbackTitleView: some View {
        let baseText = Text(title)
            .font(fallbackFont ?? .polar(.title, weight: .bold))
            .foregroundStyle(spot.onPage ? PolarColors.ink : PolarColors.onArtworkInk)
            .lineLimit(2)
            .minimumScaleFactor(0.75)
            .multilineTextAlignment(alignment == .center ? .center : .leading)
        if spot.onPage {
            baseText
        } else {
            baseText
                .shadow(color: Color.black.opacity(0.55), radius: 4, y: 1)
                .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        }
    }

    @ViewBuilder
    private func styledLogo(_ uiImage: UIImage) -> some View {
        switch look {
        case .asIs:
            if spot.onPage {
                Image(uiImage: uiImage)
                    .resizable()
                    .scaledToFit()
            } else {
                Image(uiImage: uiImage)
                    .resizable()
                    .scaledToFit()
                    .shadow(color: Color.black.opacity(0.40), radius: 5, y: 1.5)
            }
        case .silhouette:
            Image(uiImage: uiImage)
                .renderingMode(.template)
                .resizable()
                .scaledToFit()
                .foregroundStyle(Color.white)
                .shadow(color: Color.black.opacity(0.38), radius: 6, y: 1.5)
        case .silhouetteDark:
            Image(uiImage: uiImage)
                .renderingMode(.template)
                .resizable()
                .scaledToFit()
                .foregroundStyle(Color(red: 0.08, green: 0.08, blue: 0.10))
                .shadow(color: Color.white.opacity(0.55), radius: 5, y: 1)
        case .haloLight:
            Image(uiImage: uiImage)
                .resizable()
                .scaledToFit()
                .shadow(color: Color.white.opacity(0.82), radius: 4.5, y: 0)
        case .haloDark:
            Image(uiImage: uiImage)
                .resizable()
                .scaledToFit()
                .shadow(color: Color.black.opacity(0.78), radius: 5, y: 0.5)
        }
    }
}
