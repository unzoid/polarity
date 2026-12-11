import CoreGraphics
import Foundation
import SwiftUI

/// Custom counter-clockwise resume-play glyph marking the "Last used" source across iOS and Apple TV
/// (exact geometric twin of `LastUsed` in `src/components/icons.tsx`).
public struct PolarLastUsedGlyph: View {
    public let size: CGFloat

    public init(size: CGFloat = 15) {
        self.size = size
    }

    public var body: some View {
        ZStack {
            LastUsedArcShape()
                .stroke(style: StrokeStyle(lineWidth: size * 0.10, lineCap: .round, lineJoin: .round))
            LastUsedPlayShape()
                .fill()
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

private struct LastUsedArcShape: Shape {
    func path(in rect: CGRect) -> Path {
        let sx = rect.width / 16.0
        let sy = rect.height / 16.0
        var path = Path()
        // Counter-clockwise arc from 180° (left) through bottom/right/top to ~225° (top-left)
        path.addArc(
            center: CGPoint(x: 8.0 * sx, y: 8.0 * sy),
            radius: 4.8 * min(sx, sy),
            startAngle: .degrees(180),
            endAngle: .degrees(-135),
            clockwise: true
        )
        path.addLine(to: CGPoint(x: 3.0 * sx, y: 6.2 * sy))
        // Arrowhead corner at top-left
        path.move(to: CGPoint(x: 3.0 * sx, y: 3.4 * sy))
        path.addLine(to: CGPoint(x: 3.0 * sx, y: 6.2 * sy))
        path.addLine(to: CGPoint(x: 5.8 * sx, y: 6.2 * sy))
        return path
    }
}

private struct LastUsedPlayShape: Shape {
    func path(in rect: CGRect) -> Path {
        let sx = rect.width / 16.0
        let sy = rect.height / 16.0
        var path = Path()
        path.move(to: CGPoint(x: 7.1 * sx, y: 6.1 * sy))
        path.addLine(to: CGPoint(x: 10.1 * sx, y: 8.0 * sy))
        path.addLine(to: CGPoint(x: 7.1 * sx, y: 9.9 * sy))
        path.closeSubpath()
        return path
    }
}
import UIKit

/// Polarity's `"pδlarity"` wordmark rendered as a crisp template image in monochrome ink
/// (`#F5F5F7` dark, `#1D1D1F` at `0.88` light — never accented or gradient-filled).
/// Optionally appends a hairline divider and section name (`wordmark | name`, `19pt SemiBold`, `ink 0.78`).
public struct PolarWordmark: View {
    /// Normalized unit rect of the `δ` glyph within `polarity-white.png` (`700×190 px`).
    public static let deltaGlyphUnitRect = CGRect(x: 0.1786, y: 0.0474, width: 0.1443, height: 0.7211)
    /// Intrinsic width / height aspect ratio of `polarity-white.png` (`700 / 190`).
    public static let aspectRatio: CGFloat = 700.0 / 190.0

    public let height: CGFloat
    public let sectionTitle: String?
    public let bundle: Bundle

    @Environment(\.colorScheme) private var colorScheme

    private static let mainBundleImage: UIImage? = loadImage(in: .main)

    public init(
        height: CGFloat = 24,
        sectionTitle: String? = nil,
        bundle: Bundle = .main
    ) {
        self.height = height
        self.sectionTitle = sectionTitle
        self.bundle = bundle
    }

    private static func loadImage(in bundle: Bundle) -> UIImage? {
        if let path = bundle.path(forResource: "polarity-white", ofType: "png")
            ?? bundle.path(forResource: "polarity-white", ofType: "png", inDirectory: "Resources") {
            return UIImage(contentsOfFile: path)
        }
        return UIImage(named: "polarity-white", in: bundle, compatibleWith: nil)
    }

    private var resolvedImage: UIImage? {
        bundle == .main ? Self.mainBundleImage : Self.loadImage(in: bundle)
    }

    private var wordmarkInk: Color {
        if colorScheme == .light {
            Color(red: 29.0 / 255.0, green: 29.0 / 255.0, blue: 31.0 / 255.0, opacity: 0.88)
        } else {
            Color(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0)
        }
    }

    private var accessibilityText: String {
        if let sectionTitle, !sectionTitle.isEmpty {
            return PolarL10n.format("apple_browse.wordmarkWithSection", defaultValue: "Polarity, %1$@", sectionTitle)
        }
        return "Polarity"
    }

    public var body: some View {
        HStack(alignment: .center, spacing: 10) {
            wordmarkGlyph

            if let sectionTitle, !sectionTitle.isEmpty {
                Rectangle()
                    .fill(PolarColors.hairlineStrong)
                    .frame(width: 1, height: max(16, height * 0.78))
                    .accessibilityHidden(true)

                Text(sectionTitle)
                    .font(.polar(19, weight: .semibold, relativeTo: .title3))
                    .foregroundStyle(PolarColors.ink.opacity(0.78))
                    .lineLimit(1)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityText)
        .accessibilityAddTraits(.isHeader)
    }

    @ViewBuilder
    private var wordmarkGlyph: some View {
        if let image = resolvedImage {
            Image(uiImage: image)
                .renderingMode(.template)
                .resizable()
                .aspectRatio(contentMode: .fit)
                .frame(height: height)
                .foregroundStyle(wordmarkInk)
                .environment(\.layoutDirection, .leftToRight)
        } else {
            PolarFullLogo(height: height, color: wordmarkInk)
        }
    }
}

/// Vector shape of Polarity's delta mark (`δ`), extracted directly from `AppIcon.icon/Assets/delta.svg`.
/// Fill with `FillStyle(eoFill: true)` to preserve the inner ring cutout.
public struct PolarBrandMarkShape: Shape {
    private struct CachedPath: @unchecked Sendable {
        let cgPath: CGPath
    }

    private static let viewBox = CGSize(width: 1024, height: 1024)
    private static let deltaSVGPath =
        "M279.04,143.36 L734.72,143.36 L734.72,261.12 L466.43,261.12 " +
        "L672.77,437.76 A245.76 250.88 0 1 1 437.76,391.68 L279.04,256.00 Z " +
        "M401.92,629.76 a112.64,128.00 0 1 0 225.28,0 a112.64,128.00 0 1 0 -225.28,0 Z"
    private static let cached = CachedPath(cgPath: PolarSVGPath.cgPath(from: deltaSVGPath))

    public init() {}

    public var layoutDirectionBehavior: LayoutDirectionBehavior { .fixed }

    public func path(in rect: CGRect) -> Path {
        PolarSVGPath.aspectFitPath(from: Self.cached.cgPath, in: rect, viewBox: Self.viewBox)
    }

    /// Returns an aspect-fitted `CGPath` of Polarity's `δ` mark inside `rect` for Core Animation layers.
    public static func cgPath(in rect: CGRect) -> CGPath {
        PolarSVGPath.aspectFitPath(from: cached.cgPath, in: rect, viewBox: viewBox).cgPath
    }
}

/// Polarity's standalone template delta mark (`δ`), tintable via `color` or SwiftUI `.foregroundStyle(...)`.
public struct PolarBrandMark: View {
    public let size: CGFloat
    public let color: Color?

    public init(size: CGFloat = 28, color: Color? = nil) {
        self.size = size
        self.color = color
    }

    public var body: some View {
        Group {
            if let color {
                PolarBrandMarkShape()
                    .fill(color, style: FillStyle(eoFill: true))
            } else {
                PolarBrandMarkShape()
                    .fill(.foreground, style: FillStyle(eoFill: true))
            }
        }
        .frame(width: size, height: size)
        .environment(\.layoutDirection, .leftToRight)
        .accessibilityLabel("Polarity")
    }
}

/// Vector shape of Polarity's full `"pδlarity"` wordmark, extracted directly from
/// `assets/brand/polarity-colored.svg` and tight-cropped to its glyph bounds.
/// Fill with `FillStyle(eoFill: true)` to preserve inner glyph counters (`p`, `δ`, `a`).
public struct PolarFullLogoShape: Shape {
    private struct CachedPath: @unchecked Sendable {
        let cgPath: CGPath
        let viewBox: CGSize
    }

    // Exact official glyph outlines from `assets/brand/polarity-colored.svg` (`viewBox="0 0 260 100"`).
    private static let wordmarkLettersSVGPath =
        "M13.88 85.08V39.256H22.008V43.672C23.2453 41.9653 24.7813 40.6853 26.616 39.832" +
        "C28.4933 38.936 30.52 38.488 32.696 38.488C35.768 38.488 38.392 39.2347 40.568 40.728" +
        "C42.7867 42.2213 44.472 44.2267 45.624 46.744C46.8187 49.2187 47.416 51.9707 47.416 55" +
        "C47.416 58.0293 46.8187 60.824 45.624 63.384C44.4293 65.944 42.7227 67.992 40.504 69.528" +
        "C38.328 71.0213 35.7253 71.768 32.696 71.768C30.008 71.768 27.768 71.2133 25.976 70.104" +
        "C24.2267 68.9947 22.9253 67.8427 22.072 66.648V85.08H13.88Z" +
        "M30.52 64.6C32.2267 64.6 33.72 64.1733 35 63.32C36.28 62.424 37.2827 61.2507 38.008 59.8" +
        "C38.7333 58.3493 39.096 56.7493 39.096 55C39.096 52.9947 38.6907 51.3093 37.88 49.944" +
        "C37.112 48.536 36.0667 47.4693 34.744 46.744C33.464 46.0187 32.056 45.656 30.52 45.656" +
        "C28.8987 45.656 27.448 46.0613 26.168 46.872C24.888 47.6827 23.864 48.8133 23.096 50.264" +
        "C22.3707 51.672 22.008 53.2933 22.008 55.128C22.008 56.8773 22.3707 58.4773 23.096 59.928" +
        "C23.8213 61.3787 24.824 62.5307 26.104 63.384C27.384 64.1947 28.856 64.6 30.52 64.6Z" +
        "M94.7003 71V26.2H102.892V71H94.7003Z" +
        "M120.428 71.768C118.551 71.768 116.802 71.384 115.18 70.616C113.559 69.848 112.236 68.76 111.212 67.352" +
        "C110.231 65.9013 109.74 64.1947 109.74 62.232C109.74 59.8853 110.316 57.9653 111.468 56.472" +
        "C112.62 54.9787 114.199 53.8693 116.204 53.144C118.252 52.4187 120.535 52.056 123.052 52.056H130.604" +
        "C130.604 50.6053 130.37 49.3893 129.9 48.408C129.474 47.4267 128.812 46.68 127.916 46.168" +
        "C127.063 45.6133 125.996 45.336 124.716 45.336C123.223 45.336 121.879 45.6773 120.684 46.36" +
        "C119.532 47 118.828 48.088 118.572 49.624H110.38C110.594 47.32 111.383 45.336 112.748 43.672" +
        "C114.114 42.008 115.863 40.728 117.996 39.832C120.13 38.936 122.412 38.488 124.844 38.488" +
        "C127.831 38.488 130.348 39.0427 132.396 40.152C134.487 41.2613 136.087 42.84 137.196 44.888" +
        "C138.306 46.8933 138.86 49.2827 138.86 52.056V61.72C138.946 62.6587 139.287 63.2987 139.884 63.64" +
        "C140.482 63.9813 141.271 64.152 142.252 64.152V71C140.247 71 138.562 70.808 137.196 70.424" +
        "C135.874 70.04 134.786 69.4853 133.932 68.76C133.079 67.992 132.354 67.032 131.756 65.88" +
        "C130.775 67.544 129.239 68.952 127.148 70.104C125.1 71.2133 122.86 71.768 120.428 71.768Z" +
        "M122.796 65.176C124.204 65.176 125.484 64.856 126.636 64.216C127.831 63.576 128.791 62.68 129.516 61.528" +
        "C130.242 60.376 130.604 59.0533 130.604 57.56V57.304H123.564C122.626 57.304 121.73 57.4533 120.876 57.752" +
        "C120.023 58.008 119.34 58.4347 118.828 59.032C118.316 59.5867 118.06 60.3547 118.06 61.336" +
        "C118.06 62.6587 118.508 63.64 119.404 64.28C120.343 64.8773 121.474 65.176 122.796 65.176Z" +
        "M148.2 71V39.256H156.328V43.992C157.438 42.2 158.846 40.8347 160.552 39.896" +
        "C162.259 38.9573 164.158 38.488 166.248 38.488V47.064H164.072C161.47 47.064 159.528 47.6827 158.248 48.92" +
        "C156.968 50.1573 156.328 52.2267 156.328 55.128V71H148.2Z" +
        "M176.491 35.16C175.041 35.16 173.782 34.648 172.715 33.624C171.691 32.5573 171.179 31.2987 171.179 29.848" +
        "C171.179 28.3547 171.691 27.096 172.715 26.072C173.782 25.048 175.041 24.536 176.491 24.536" +
        "C177.985 24.536 179.243 25.048 180.267 26.072C181.291 27.096 181.803 28.3547 181.803 29.848" +
        "C181.803 31.2987 181.291 32.5573 180.267 33.624C179.243 34.648 177.985 35.16 176.491 35.16Z" +
        "M172.395 71V39.256H180.587V71H172.395Z" +
        "M201.055 71C197.642 71 195.061 70.168 193.311 68.504C191.605 66.84 190.751 64.344 190.751 61.016V46.104" +
        "H186.655V39.256H190.751V31.512H198.943V39.256H206.175V46.104H198.943V61.08" +
        "C198.943 62.2747 199.263 63.0853 199.903 63.512C200.543 63.9387 201.375 64.152 202.399 64.152H206.175V71H201.055Z" +
        "M215.957 85.08L222.933 69.528L210.069 39.256H219.221L227.413 60.888L235.797 39.256H244.437L224.597 85.08H215.957Z"

    private static let deltaSVGPath =
        "M58.3 26.2H86.2V33.1H70.08L82.49 44.15A16.7 15.95 0 1 1 66.56 40.46L58.3 33.1Z" +
        "M62.5 55.82a8.6 8.95 0 1 0 17.2 0a8.6 8.95 0 1 0 -17.2 0Z"

    private static let cached: CachedPath = {
        let combined = CGMutablePath()
        combined.addPath(PolarSVGPath.cgPath(from: wordmarkLettersSVGPath))
        combined.addPath(PolarSVGPath.cgPath(from: deltaSVGPath))
        let bounds = combined.boundingBoxOfPath
        guard !bounds.isEmpty, bounds.width > 0, bounds.height > 0 else {
            return CachedPath(cgPath: combined, viewBox: CGSize(width: 260, height: 100))
        }
        var shift = CGAffineTransform(translationX: -bounds.minX, y: -bounds.minY)
        let normalized = combined.copy(using: &shift) ?? combined
        return CachedPath(cgPath: normalized, viewBox: bounds.size)
    }()

    /// Tight width / height aspect ratio of the `"pδlarity"` wordmark glyphs (~3.81).
    public static var aspectRatio: CGFloat {
        guard cached.viewBox.height > 0 else { return 3.81 }
        return cached.viewBox.width / cached.viewBox.height
    }

    public init() {}

    public var layoutDirectionBehavior: LayoutDirectionBehavior { .fixed }

    public func path(in rect: CGRect) -> Path {
        PolarSVGPath.aspectFitPath(from: Self.cached.cgPath, in: rect, viewBox: Self.cached.viewBox)
    }

    /// Returns an aspect-fitted `CGPath` of Polarity's full `"pδlarity"` wordmark inside `rect`.
    public static func cgPath(in rect: CGRect) -> CGPath {
        PolarSVGPath.aspectFitPath(from: cached.cgPath, in: rect, viewBox: cached.viewBox).cgPath
    }
}

/// Crisp, resolution-independent full Polarity logo (`"pδlarity"`), matching `assets/brand/polarity-colored.svg`
/// and `src/assets/polarity-white.png`. Scalable via `height` and tintable via `color` or SwiftUI
/// `.foregroundStyle(...)`. Never mirrors in RTL layouts.
public struct PolarFullLogo: View {
    /// Tight width / height aspect ratio of the full `"pδlarity"` logo (~3.81).
    public static var aspectRatio: CGFloat { PolarFullLogoShape.aspectRatio }

    public let height: CGFloat
    public let color: Color?

    public init(height: CGFloat = 32, color: Color? = nil) {
        self.height = height
        self.color = color
    }

    public var body: some View {
        Group {
            if let color {
                PolarFullLogoShape()
                    .fill(color, style: FillStyle(eoFill: true))
            } else {
                PolarFullLogoShape()
                    .fill(.foreground, style: FillStyle(eoFill: true))
            }
        }
        .frame(width: (height * Self.aspectRatio).rounded(), height: height)
        .environment(\.layoutDirection, .leftToRight)
        .accessibilityLabel("Polarity")
    }
}

/// Polarity's signature horizon backdrop for Sign-In, Profile Switcher, Edit Profile, first-run, and About
/// (`src/components/HorizonGlow.tsx` & `src/styles/account.css`, commit `09618296`).
/// Renders static automatically under Reduce Motion or iOS Low Power Mode.
public struct PolarHorizonGlow: View {
    /// Recommended control scrim (`rgb(10,10,12,.55)`) for interactive buttons placed over the warm horizon.
    public static let controlScrim = Color(red: 10.0 / 255.0, green: 10.0 / 255.0, blue: 12.0 / 255.0, opacity: 0.55)

    /// Calibrated subtle intensity shared across full-screen stages (cold-launch intro, profile-switch curtain,
    /// and startup profile picker) so the horizon glows softly out of canvas black and Timeline B hands off pixel-identically.
    public static let stageIntensity: Double = 0.42

    public let animated: Bool
    public let intensity: Double

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.motionReduced) private var reduceMotion
    @State private var isLowPowerMode = Self.currentLowPowerMode()
    @State private var drift = false

    public init(animated: Bool = false, intensity: Double = 1.0) {
        self.animated = animated
        self.intensity = intensity
    }

    private static func currentLowPowerMode() -> Bool {
        #if os(iOS)
        ProcessInfo.processInfo.isLowPowerModeEnabled
        #else
        false
        #endif
    }

    private var shouldAnimate: Bool {
        animated && !reduceMotion && !isLowPowerMode
    }

    /// Shared horizon gradient stops for both SwiftUI `PolarHorizonGlow` and Core Animation stage layers.
    public static func horizonStops(for colorScheme: ColorScheme, intensity: Double = 1.0) -> [Gradient.Stop] {
        let clamped = min(1.0, max(0.0, intensity))
        let baseAlpha = colorScheme == .light ? min(1.0, clamped * 1.25) : clamped
        let soften = 1.0 - clamped
        func weight(_ falloff: Double) -> Double {
            baseAlpha * (1.0 - soften * falloff)
        }
        if colorScheme == .light {
            return [
                .init(color: Color(polarHex: "#F7BBC6").opacity(weight(0.00)), location: 0.00),
                .init(color: Color(polarHex: "#FFCBA6").opacity(weight(0.08)), location: 0.06),
                .init(color: Color(polarHex: "#F9ADC1").opacity(weight(0.16)), location: 0.105),
                .init(color: Color(polarHex: "#D0B9FB").opacity(weight(0.24)), location: 0.16),
                .init(color: Color(polarHex: "#E7DDFC").opacity(weight(0.32)), location: 0.235),
                .init(color: Color(polarHex: "#EEE7FB").opacity(0.60 * weight(0.38)), location: 0.32),
                .init(color: .clear, location: 0.44),
            ]
        } else {
            return [
                .init(color: Color(polarHex: "#D4688A").opacity(weight(0.00)), location: 0.00),
                .init(color: Color(polarHex: "#F2876C").opacity(weight(0.10)), location: 0.06),
                .init(color: Color(polarHex: "#F66B8B").opacity(weight(0.20)), location: 0.105),
                .init(color: Color(polarHex: "#9A55EC").opacity(weight(0.30)), location: 0.16),
                .init(color: Color(polarHex: "#531F87").opacity(weight(0.40)), location: 0.235),
                .init(color: Color(polarHex: "#24123F").opacity(0.60 * weight(0.48)), location: 0.32),
                .init(color: .clear, location: 0.44),
            ]
        }
    }

    /// Shared sky-haze peak opacity (`#7EA6FF`) for both SwiftUI `PolarHorizonGlow` and stage layers.
    public static func skyHazeOpacity(for colorScheme: ColorScheme, intensity: Double = 1.0) -> Double {
        let clamped = min(1.0, max(0.0, intensity))
        let base = colorScheme == .light ? 0.16 : 0.10
        return base * (0.35 + 0.65 * clamped)
    }

    private var horizonStops: [Gradient.Stop] {
        Self.horizonStops(for: colorScheme, intensity: intensity)
    }

    private var skyHazeOpacity: Double {
        Self.skyHazeOpacity(for: colorScheme, intensity: intensity)
    }

    public var body: some View {
        GeometryReader { geo in
            ZStack {
                PolarColors.canvas

                // Horizon band rising from the bottom edge toward the upper canvas.
                LinearGradient(
                    stops: horizonStops,
                    startPoint: .bottom,
                    endPoint: .top
                )
                .scaleEffect(
                    x: shouldAnimate && drift ? 1.04 : 1.0,
                    y: shouldAnimate && drift ? 1.05 : 1.0,
                    anchor: .bottom
                )

                // Cool periwinkle sky haze high on the trailing edge (`#7EA6FF`).
                RadialGradient(
                    stops: [
                        .init(color: Color(polarHex: "#7EA6FF").opacity(skyHazeOpacity), location: 0.0),
                        .init(color: Color(polarHex: "#7EA6FF").opacity(skyHazeOpacity * 0.45), location: 0.48),
                        .init(color: .clear, location: 1.0),
                    ],
                    center: UnitPoint(
                        x: shouldAnimate && drift ? 0.84 : 0.88,
                        y: shouldAnimate && drift ? -0.04 : -0.08
                    ),
                    startRadius: 0,
                    endRadius: max(geo.size.width, geo.size.height) * 0.56
                )
            }
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .task(id: shouldAnimate) {
            guard shouldAnimate else {
                drift = false
                return
            }
            drift = false
            withAnimation(.easeInOut(duration: 9.0).repeatForever(autoreverses: true)) {
                drift = true
            }
        }
        #if os(iOS)
        .onReceive(NotificationCenter.default.publisher(for: .NSProcessInfoPowerStateDidChange)) { _ in
            isLowPowerMode = ProcessInfo.processInfo.isLowPowerModeEnabled
        }
        #endif
    }
}
