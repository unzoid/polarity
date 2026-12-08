import CoreGraphics
import Foundation
import SwiftUI
import UIKit

/// Polarity's `"pδlarity"` wordmark rendered as a crisp template image in monochrome ink
/// (`#F5F5F7` dark, `#1D1D1F` at `0.88` light — never accented or gradient-filled).
/// Optionally appends a hairline divider and section name (`wordmark | name`, `19pt SemiBold`, `ink 0.78`).
public struct PolarWordmark: View {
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
            HStack(spacing: max(4, height * 0.18)) {
                PolarBrandMark(size: height, color: wordmarkInk)
                Text("polarity")
                    .font(.polar(height * 0.96, weight: .bold, relativeTo: .title2))
                    .tracking(-0.02 * height)
                    .foregroundStyle(wordmarkInk)
            }
            .environment(\.layoutDirection, .leftToRight)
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

/// Polarity's signature horizon backdrop for Sign-In, Profile Switcher, Edit Profile, first-run, and About
/// (`src/components/HorizonGlow.tsx` & `src/styles/account.css`, commit `09618296`).
/// Renders static automatically under Reduce Motion or iOS Low Power Mode.
public struct PolarHorizonGlow: View {
    /// Recommended control scrim (`rgb(10,10,12,.55)`) for interactive buttons placed over the warm horizon.
    public static let controlScrim = Color(red: 10.0 / 255.0, green: 10.0 / 255.0, blue: 12.0 / 255.0, opacity: 0.55)

    public let animated: Bool

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion
    @State private var isLowPowerMode = Self.currentLowPowerMode()
    @State private var drift = false

    public init(animated: Bool = false) {
        self.animated = animated
    }

    private static func currentLowPowerMode() -> Bool {
        #if os(iOS)
        ProcessInfo.processInfo.isLowPowerModeEnabled
        #else
        false
        #endif
    }

    private var shouldAnimate: Bool {
        animated && !reduceMotion && !systemReduceMotion && !isLowPowerMode
    }

    private var horizonStops: [Gradient.Stop] {
        if colorScheme == .light {
            [
                .init(color: Color(polarHex: "#F7BBC6"), location: 0.00),
                .init(color: Color(polarHex: "#FFCBA6"), location: 0.06),
                .init(color: Color(polarHex: "#F9ADC1"), location: 0.105),
                .init(color: Color(polarHex: "#D0B9FB"), location: 0.16),
                .init(color: Color(polarHex: "#E7DDFC"), location: 0.235),
                .init(color: Color(polarHex: "#EEE7FB").opacity(0.60), location: 0.32),
                .init(color: .clear, location: 0.44),
            ]
        } else {
            [
                .init(color: Color(polarHex: "#D4688A"), location: 0.00),
                .init(color: Color(polarHex: "#F2876C"), location: 0.06),
                .init(color: Color(polarHex: "#F66B8B"), location: 0.105),
                .init(color: Color(polarHex: "#9A55EC"), location: 0.16),
                .init(color: Color(polarHex: "#531F87"), location: 0.235),
                .init(color: Color(polarHex: "#24123F").opacity(0.60), location: 0.32),
                .init(color: .clear, location: 0.44),
            ]
        }
    }

    private var skyHazeOpacity: Double {
        colorScheme == .light ? 0.16 : 0.10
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
