import CoreGraphics
import Foundation
import SwiftUI
import UIKit

/// Dominant ambient page colour extracted from a hero artwork:
/// deep cinematic hue in dark mode (rejecting muddy browns/olives/puke-greens),
/// soft pastel wash in light mode, and a subtle top-right radial glow.
public struct ArtTint: Equatable, Sendable {
    public let darkRed: Double
    public let darkGreen: Double
    public let darkBlue: Double
    public let lightRed: Double
    public let lightGreen: Double
    public let lightBlue: Double
    /// The same hue, lit: the directional beam radiating from the top-right corner.
    public let glowRed: Double
    public let glowGreen: Double
    public let glowBlue: Double

    public var darkColor: Color {
        Color(red: darkRed, green: darkGreen, blue: darkBlue)
    }

    public var lightColor: Color {
        Color(red: lightRed, green: lightGreen, blue: lightBlue)
    }

    public var glowColor: Color {
        Color(red: glowRed, green: glowGreen, blue: glowBlue)
    }

    /// Adaptive color that automatically resolves to `lightColor` in Light Mode and `darkColor` in Dark Mode.
    public var adaptiveColor: Color {
        let dr = darkRed, dg = darkGreen, db = darkBlue
        let lr = lightRed, lg = lightGreen, lb = lightBlue
        return Color(UIColor { traits in
            if traits.userInterfaceStyle == .light {
                UIColor(red: lr, green: lg, blue: lb, alpha: 1)
            } else {
                UIColor(red: dr, green: dg, blue: db, alpha: 1)
            }
        })
    }

    public func color(for scheme: ColorScheme) -> Color {
        scheme == .light ? lightColor : darkColor
    }

    /// Curated cinema Obsidian-Slate tint (`h = 236°`) used whenever artwork has no flattering cinematic hue.
    public static let obsidianFallback: ArtTint = {
        let darkRGB = ArtTintExtractor.hslToRgb(h: 236.0, s: 0.14, l: 0.048)
        let glowRGB = ArtTintExtractor.hslToRgb(h: 236.0, s: 0.18, l: 0.175)
        let lightRGB = ArtTintExtractor.hslToRgb(h: 236.0, s: 0.12, l: 0.92)
        return ArtTint(
            darkRed: darkRGB.0,
            darkGreen: darkRGB.1,
            darkBlue: darkRGB.2,
            lightRed: lightRGB.0,
            lightGreen: lightRGB.1,
            lightBlue: lightRGB.2,
            glowRed: glowRGB.0,
            glowGreen: glowRGB.1,
            glowBlue: glowRGB.2
        )
    }()
}

private final class ArtTintBox: Sendable {
    let value: ArtTint

    init(_ value: ArtTint) {
        self.value = value
    }
}

/// Computes and caches cinematic dominant ambient colours for artwork URLs,
/// filtering out unflattering muddy browns, olives, chartreuses, beiges, and murky grays.
public actor ArtTintExtractor {
    public static let shared = ArtTintExtractor()

    private nonisolated(unsafe) let cache: NSCache<NSString, ArtTintBox>

    private init() {
        let cache = NSCache<NSString, ArtTintBox>()
        cache.countLimit = 256
        self.cache = cache
    }

    public func tint(for urlString: String?) async -> ArtTint? {
        guard let urlString, !urlString.isEmpty else { return nil }
        if let hit = cache.object(forKey: urlString as NSString) {
            return hit.value
        }

        let image: UIImage?
        if let cached = ImagePipeline.shared.cachedImageNow(
            for: urlString,
            sizes: ImagePipeline.canonicalSizes
        ) {
            image = cached
        } else {
            image = await ImagePipeline.shared.load(urlString: urlString, maxPixelSize: 320)
        }
        guard let image else { return nil }

        let extracted = await Task.detached(priority: .utility) {
            Self.extractTint(from: image)
        }.value
        guard let extracted else { return nil }

        cache.setObject(ArtTintBox(extracted), forKey: urlString as NSString)
        return extracted
    }

    /// Smart Cinematic Color Filter:
    /// 48×48 RGB sampling into 36 hue bins (10° each) with pixel-level rejection of sickly yellows/olives/limes,
    /// muddy browns/skin/beiges, and murky dark reds, scored by vividness × cinematic hue appeal, falling back
    /// gracefully to `ArtTint.obsidianFallback` when no flattering cinematic hue survives.
    public nonisolated static func extractTint(from image: UIImage) -> ArtTint? {
        guard let cgImage = image.cgImage else { return nil }
        let width = 48
        let height = 48
        let bytesPerRow = width * 4
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()

        guard let ctx = CGContext(
            data: &pixels,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: bytesPerRow,
            space: colorSpace,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        ) else {
            return nil
        }
        ctx.interpolationQuality = .low
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))

        let bins = 36
        var weight = [Double](repeating: 0, count: bins)
        var vividWeight = [Double](repeating: 0, count: bins)
        var satSum = [Double](repeating: 0, count: bins)
        var lightSum = [Double](repeating: 0, count: bins)
        var sinSum = [Double](repeating: 0, count: bins)
        var cosSum = [Double](repeating: 0, count: bins)
        var validPixels = 0

        var idx = 0
        while idx < pixels.count {
            let r = Double(pixels[idx]) / 255.0
            let g = Double(pixels[idx + 1]) / 255.0
            let b = Double(pixels[idx + 2]) / 255.0
            idx += 4

            let maxC = max(r, max(g, b))
            let minC = min(r, min(g, b))
            let l = (maxC + minC) * 0.5
            if l < 0.08 || l > 0.90 { continue }
            validPixels += 1

            let d = maxC - minC
            let s = d == 0 ? 0 : d / (1.0 - abs(2.0 * l - 1.0))
            if s < 0.18 { continue }

            var h = 0.0
            if d > 0 {
                if maxC == r {
                    h = ((g - b) / d).truncatingRemainder(dividingBy: 6.0)
                } else if maxC == g {
                    h = (b - r) / d + 2.0
                } else {
                    h = (r - g) / d + 4.0
                }
                h *= 60.0
                if h < 0 { h += 360.0 }
            }

            // Pixel-level bad-color gate:
            // 1) Hard-reject sickly yellow, olive, puke-green, chartreuse, neon lime.
            if h >= 54.0 && h < 142.0 { continue }
            // 2) Reject muddy brown, rust, terracotta, skin, beige, tan unless true luminous high-chroma amber-gold.
            if h >= 6.0 && h < 54.0 {
                guard s >= 0.72 && l >= 0.36 && l <= 0.64 else { continue }
            }
            // 3) Reject murky dark-brown reds.
            if h < 6.0 && (s < 0.50 || l < 0.22) { continue }

            let chroma = s * (1.0 - abs(2.0 * l - 1.0))
            let w = chroma * pow(s, 0.75)
            let bin = min(bins - 1, max(0, Int(floor((h / 360.0) * Double(bins))) % bins))
            let rad = h * .pi / 180.0

            weight[bin] += w
            satSum[bin] += w * s
            lightSum[bin] += w * l
            sinSum[bin] += w * sin(rad)
            cosSum[bin] += w * cos(rad)

            let isCool = h >= 175.0 && h < 275.0
            if s >= (isCool ? 0.26 : 0.42) && l >= 0.14 && l <= 0.76 {
                vividWeight[bin] += w
            }
        }

        let minVividThreshold = Double(max(validPixels, 1)) * 0.010

        var bestScore = 0.0
        var bestHue = 236.0
        var bestMeanS = 0.0
        var bestShare = 0.0

        for i in 0..<bins {
            let prev = (i + bins - 1) % bins
            let next = (i + 1) % bins

            let sWeight = weight[prev] * 0.45 + weight[i] + weight[next] * 0.45
            guard sWeight > 1e-9 else { continue }

            let smoothVivid = vividWeight[prev] * 0.45 + vividWeight[i] + vividWeight[next] * 0.45
            guard smoothVivid >= minVividThreshold else { continue }

            let meanS = (satSum[prev] * 0.45 + satSum[i] + satSum[next] * 0.45) / sWeight
            let meanL = (lightSum[prev] * 0.45 + lightSum[i] + lightSum[next] * 0.45) / sWeight
            let sSin = sinSum[prev] * 0.45 + sinSum[i] + sinSum[next] * 0.45
            let sCos = cosSum[prev] * 0.45 + cosSum[i] + cosSum[next] * 0.45
            var meanH = atan2(sSin, sCos) * 180.0 / .pi
            if meanH < 0 { meanH += 360.0 }

            let isCool = meanH >= 175.0 && meanH < 275.0
            guard meanS >= (isCool ? 0.24 : 0.40) else { continue }

            let appeal: Double
            if (meanH >= 332.0 || meanH < 6.0) && meanS >= 0.48 {
                appeal = 1.30 // Crimson / ruby / burgundy
            } else if meanH >= 210.0 && meanH < 260.0 {
                appeal = 1.25 // Midnight cobalt / sapphire
            } else if meanH >= 174.0 && meanH < 210.0 {
                appeal = 1.18 // Deep ocean teal
            } else if meanH >= 260.0 && meanH < 312.0 {
                appeal = 1.12 // Royal indigo / violet / plum
            } else if meanH >= 312.0 && meanH < 332.0 {
                appeal = 1.06 // Deep wine / berry
            } else if meanH >= 142.0 && meanH < 174.0 && meanS >= 0.42 {
                appeal = 0.75 // Deep emerald / pine
            } else if meanH >= 6.0 && meanH < 54.0 && meanS >= 0.74 && meanL >= 0.40 && meanL <= 0.60 {
                appeal = 0.30 // High-chroma luminous gold only
            } else {
                appeal = 0.0
            }
            guard appeal > 0 else { continue }

            let score = smoothVivid * appeal * (0.6 + 0.4 * meanS)
            if score > bestScore {
                bestScore = score
                bestHue = meanH
                bestMeanS = meanS
                bestShare = smoothVivid / Double(max(validPixels, 1))
            }
        }

        guard bestScore > 0 else {
            return .obsidianFallback
        }

        // Pull 0°..<6° gently toward wine-crimson so dark reds never drift brown.
        let finalHue = bestHue < 6.0 ? (355.0 + bestHue * 0.5) : bestHue
        let intensity = min(1.0, max(0.35, bestShare * 14.0))
        let isAmber = finalHue >= 20.0 && finalHue < 54.0

        let darkS = isAmber ? min(0.46, bestMeanS * 0.58) : min(0.58, max(0.32, bestMeanS * 0.74))
        let darkL = 0.080 + 0.048 * intensity
        let glowS = isAmber ? min(0.54, darkS * 1.10) : min(0.66, darkS * 1.08)
        let glowL = 0.25 + 0.10 * intensity
        let lightS = min(0.42, darkS * 0.85)
        let lightL = 0.91 - 0.03 * intensity

        let darkRGB = hslToRgb(h: finalHue, s: darkS, l: darkL)
        let lightRGB = hslToRgb(h: finalHue, s: lightS, l: lightL)
        let glowRGB = hslToRgb(h: finalHue, s: glowS, l: glowL)
        return ArtTint(
            darkRed: darkRGB.0,
            darkGreen: darkRGB.1,
            darkBlue: darkRGB.2,
            lightRed: lightRGB.0,
            lightGreen: lightRGB.1,
            lightBlue: lightRGB.2,
            glowRed: glowRGB.0,
            glowGreen: glowRGB.1,
            glowBlue: glowRGB.2
        )
    }

    nonisolated static func hslToRgb(h: Double, s: Double, l: Double) -> (Double, Double, Double) {
        let hue = ((h.truncatingRemainder(dividingBy: 360.0)) + 360.0).truncatingRemainder(dividingBy: 360.0)
        let c = (1.0 - abs(2.0 * l - 1.0)) * s
        let hp = hue / 60.0
        let x = c * (1.0 - abs(hp.truncatingRemainder(dividingBy: 2.0) - 1.0))
        let m = l - c * 0.5
        let (r1, g1, b1): (Double, Double, Double)
        switch hp {
        case 0..<1: (r1, g1, b1) = (c, x, 0)
        case 1..<2: (r1, g1, b1) = (x, c, 0)
        case 2..<3: (r1, g1, b1) = (0, c, x)
        case 3..<4: (r1, g1, b1) = (0, x, c)
        case 4..<5: (r1, g1, b1) = (x, 0, c)
        default: (r1, g1, b1) = (c, 0, x)
        }
        return (r1 + m, g1 + m, b1 + m)
    }
}

/// Ambient hero colour wash fading smoothly into `PolarColors.canvas` (`#0A0A0A` dark / `#F4F4F6` light)
/// using Polarity's calibrated multi-stop ramp (100% 0–14%, 88%@34%, 60%@56%, 35%@76%, 18%@88%, canvas@100%)
/// over 78% of screen height (or an explicit `reach`), with a 0.9s crossfade respecting Reduce Motion.
public struct ArtTintWashView: View {
    let tint: ArtTint?
    /// Optional explicit vertical reach; when `nil`, automatically spans 78% of container/screen height.
    let reach: CGFloat?
    /// Extra seamless top bleed above `y = 0` so pull-to-refresh never shows a flat color seam.
    let overscroll: CGFloat
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.motionReduced) private var reduceMotion

    public init(tint: ArtTint?, reach: CGFloat? = nil, overscroll: CGFloat = 0) {
        self.tint = tint
        self.reach = reach
        self.overscroll = overscroll
    }

    public var body: some View {
        let resolved = tint ?? .obsidianFallback
        let isLight = colorScheme == .light
        let base = resolved.color(for: colorScheme)
        // Algebraically pre-screen `glow` over `darkColor` (`1 - (1 - B)(1 - G)`) so standard
        // source-over compositing reproduces `.blendMode(.screen)` without a full-screen offscreen pass.
        let glow: Color = isLight
            ? base
            : Color(
                red: 1.0 - (1.0 - resolved.darkRed) * (1.0 - resolved.glowRed),
                green: 1.0 - (1.0 - resolved.darkGreen) * (1.0 - resolved.glowGreen),
                blue: 1.0 - (1.0 - resolved.darkBlue) * (1.0 - resolved.glowBlue)
            )

        Group {
            if let explicitReach = reach {
                let totalHeight = max(1, explicitReach + overscroll)
                washLayers(base: base, glow: glow, isLight: isLight, washHeight: totalHeight)
                    .frame(height: totalHeight)
            } else {
                GeometryReader { geo in
                    let washHeight = max(1, geo.size.height * 0.78 + overscroll)
                    ZStack(alignment: .top) {
                        PolarColors.canvas
                        washLayers(base: base, glow: glow, isLight: isLight, washHeight: washHeight)
                            .frame(height: washHeight)
                    }
                }
            }
        }
        .animation(reduceMotion ? PolarMotion.reduced : .easeInOut(duration: 0.9), value: tint)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func washLayers(base: Color, glow: Color, isLight: Bool, washHeight: CGFloat) -> some View {
        let topFrac = Double(max(0, overscroll) / max(1, washHeight))
        let span = max(0.001, 1.0 - topFrac)
        func loc(_ t: Double) -> Double {
            min(1.0, max(0.0, topFrac + t * span))
        }

        return ZStack {
            PolarColors.canvas

            LinearGradient(
                stops: [
                    .init(color: base, location: 0.0),
                    .init(color: base, location: loc(0.14)),
                    .init(color: base.opacity(0.88), location: loc(0.34)),
                    .init(color: base.opacity(0.60), location: loc(0.56)),
                    .init(color: base.opacity(0.35), location: loc(0.76)),
                    .init(color: base.opacity(0.18), location: loc(0.88)),
                    .init(color: base.opacity(0.0), location: 1.0),
                ],
                startPoint: .top,
                endPoint: .bottom
            )

            TopTrailingRadialGlowLayout(topFraction: CGFloat(topFrac)) {
                EllipticalGradient(
                    stops: [
                        .init(color: glow.opacity(isLight ? 0.24 : 0.85), location: 0.00),
                        .init(color: glow.opacity(isLight ? 0.14 : 0.58), location: 0.28),
                        .init(color: glow.opacity(isLight ? 0.06 : 0.28), location: 0.56),
                        .init(color: glow.opacity(isLight ? 0.02 : 0.10), location: 0.80),
                        .init(color: glow.opacity(0.0), location: 1.00),
                    ],
                    center: .center,
                    startRadiusFraction: 0.0,
                    endRadiusFraction: 0.5
                )
            }
            .clipped()
        }
    }
}

/// Positions a circular radial glow square centered at the top-right `(maxX, minY + height * topFraction)`
/// with radius `min(width * 0.88, max(380, width * 0.56))`, avoiding nested `GeometryReader`s.
private struct TopTrailingRadialGlowLayout: Layout {
    let topFraction: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions(by: .zero)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let subview = subviews.first else { return }
        let radius = min(bounds.width * 0.88, max(380, bounds.width * 0.56))
        let diameter = max(1, radius * 2)
        let center = CGPoint(
            x: bounds.maxX,
            y: bounds.minY + bounds.height * topFraction
        )
        subview.place(
            at: center,
            anchor: .center,
            proposal: ProposedViewSize(width: diameter, height: diameter)
        )
    }
}
