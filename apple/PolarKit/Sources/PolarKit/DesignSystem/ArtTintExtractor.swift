import CoreGraphics
import SwiftUI
import UIKit

/// Dominant ambient page colour extracted from a hero artwork, mirroring `src/phone/tint.ts`:
/// deep and saturated in dark mode, soft pastel wash in light mode.
public struct ArtTint: Equatable, Sendable {
    public let darkRed: Double
    public let darkGreen: Double
    public let darkBlue: Double
    public let lightRed: Double
    public let lightGreen: Double
    public let lightBlue: Double
    /// The same hue, lit: the glow Home's page takes in its top-right corner, as Netflix's does.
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

    public func color(for scheme: ColorScheme) -> Color {
        scheme == .light ? lightColor : darkColor
    }
}

/// Computes and caches Netflix/Polarity-style dominant ambient colours for artwork URLs.
public actor ArtTintExtractor {
    public static let shared = ArtTintExtractor()

    private var cache: [String: ArtTint] = [:]

    public func tint(for urlString: String?) async -> ArtTint? {
        guard let urlString, !urlString.isEmpty else { return nil }
        if let hit = cache[urlString] {
            return hit
        }
        guard let image = await ImagePipeline.shared.load(urlString: urlString, maxPixelSize: 300),
              let extracted = Self.extractTint(from: image) else {
            return nil
        }
        if cache.count > 256 {
            cache.removeAll(keepingCapacity: true)
        }
        cache[urlString] = extracted
        return extracted
    }

    /// Exact port of `tintOf` in `src/phone/tint.ts`:
    /// 24-bin chroma-weighted HSL hue histogram ignoring near-black (`l < 0.06`) and near-white (`l > 0.94`).
    public static func extractTint(from image: UIImage) -> ArtTint? {
        guard let cgImage = image.cgImage else { return nil }
        let width = 32
        let height = 32
        let bytesPerRow = width * 4
        var pixels = [UInt8](repeating: 0, count: width * height * 4)

        guard let ctx = CGContext(
            data: &pixels,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: bytesPerRow,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        ) else {
            return nil
        }
        ctx.interpolationQuality = .low
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))

        let bins = 24
        var weight = [Double](repeating: 0, count: bins)
        var satSum = [Double](repeating: 0, count: bins)
        var chroma = 0.0
        var count = 0

        var idx = 0
        while idx < pixels.count {
            let r = Double(pixels[idx]) / 255.0
            let g = Double(pixels[idx + 1]) / 255.0
            let b = Double(pixels[idx + 2]) / 255.0
            idx += 4

            let maxC = max(r, max(g, b))
            let minC = min(r, min(g, b))
            let l = (maxC + minC) * 0.5
            if l < 0.06 || l > 0.94 { continue }

            let d = maxC - minC
            let s = d == 0 ? 0 : d / (1.0 - abs(2.0 * l - 1.0))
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

            let w = s * (1.0 - abs(2.0 * l - 1.0))
            let bin = min(bins - 1, max(0, Int(floor((h / 360.0) * Double(bins))) % bins))
            weight[bin] += w
            satSum[bin] += w * s
            chroma += w
            count += 1
        }

        var best = 0
        var bestW = -1.0
        for i in 0..<bins {
            let prev = (i + bins - 1) % bins
            let next = (i + 1) % bins
            let w = weight[prev] * 0.5 + weight[i] + weight[next] * 0.5
            if w > bestW {
                bestW = w
                best = i
            }
        }

        let hue = ((Double(best) + 0.5) / Double(bins)) * 360.0
        let sat = weight[best] > 0 ? satSum[best] / weight[best] : 0
        let colourful = count > 0 ? min(1.0, (chroma / Double(count)) * 4.0) : 0.0
        // `tintOf`'s own numbers: deep and still saturated (Netflix's page top for The Office is rgb(51 15 20)).
        let darkS = min(0.62, sat * (0.35 + 0.65 * colourful))
        let darkL = 0.05 + 0.08 * colourful
        let lightS = min(0.50, darkS)
        let lightL = 0.90 - 0.04 * colourful
        let glowS = min(0.7, darkS * 1.15)
        let glowL = min(0.25, darkL * 1.75 + 0.02)

        let darkRGB = hslToRgb(h: hue, s: darkS, l: darkL)
        let lightRGB = hslToRgb(h: hue, s: lightS, l: lightL)
        let glowRGB = hslToRgb(h: hue, s: glowS, l: glowL)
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

    private static func hslToRgb(h: Double, s: Double, l: Double) -> (Double, Double, Double) {
        let c = (1.0 - abs(2.0 * l - 1.0)) * s
        let hp = h / 60.0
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

/// Home's colour (`.ph-tint` in `src/styles/phone.css`, as Netflix draws it): the featured title's hue lit in
/// the top-right corner and spreading from there, deep across the top, gone into the page by the foot of the
/// featured card. It belongs to the top of the page and scrolls away with it. A new colour fades in over the
/// last.
public struct ArtTintWashView: View {
    let tint: ArtTint?
    /// How far down the page (from the top of the screen) the colour reaches.
    let reach: CGFloat
    @Environment(\.colorScheme) private var colorScheme

    public init(tint: ArtTint?, reach: CGFloat = 640) {
        self.tint = tint
        self.reach = reach
    }

    public var body: some View {
        let base = tint?.color(for: colorScheme) ?? PolarColors.canvas
        let glow = colorScheme == .light ? base : (tint?.glowColor ?? PolarColors.canvas)
        GeometryReader { geo in
            ZStack {
                PolarColors.canvas
                LinearGradient(
                    stops: [
                        .init(color: base, location: 0),
                        .init(color: base.opacity(0.85), location: 0.3),
                        .init(color: base.opacity(0.55), location: 0.6),
                        .init(color: base.opacity(0.2), location: 0.82),
                        .init(color: base.opacity(0), location: 1),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
                RadialGradient(
                    stops: [
                        .init(color: glow.opacity(0.85), location: 0),
                        .init(color: glow.opacity(0.5), location: 0.3),
                        .init(color: glow.opacity(0.16), location: 0.6),
                        .init(color: glow.opacity(0), location: 1),
                    ],
                    center: UnitPoint(x: 1.02, y: -0.04),
                    startRadius: 0,
                    endRadius: max(geo.size.width * 1.25, geo.size.height * 0.95)
                )
                .blendMode(colorScheme == .light ? .normal : .screen)
            }
        }
        .frame(height: reach)
        .mask(
            LinearGradient(
                stops: [.init(color: .black, location: 0), .init(color: .black, location: 0.72), .init(color: .clear, location: 1)],
                startPoint: .top,
                endPoint: .bottom
            )
        )
        .animation(.easeInOut(duration: 0.9), value: tint)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}
