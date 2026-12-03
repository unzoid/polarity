import SwiftUI

/// Polarity's dark cinematic palette and geometry tokens, matching `src/styles/tokens.css`.
public enum PolarColors {
    public static let canvas = Color(red: 0.039, green: 0.039, blue: 0.039) // #0A0A0A
    public static let surface = Color(red: 0.078, green: 0.078, blue: 0.094) // #141418
    public static let surfaceElevated = Color(red: 0.118, green: 0.118, blue: 0.141) // #1E1E24
    /// Settings → Appearance → Accent (kept current by `AppModel`).
    public static var accent: Color { accentStorage }
    nonisolated(unsafe) static var accentStorage = Color(red: 0.486, green: 0.420, blue: 1.0) // #7C6BFF

    public static func applyAccent(_ hex: String) {
        accentStorage = Color(polarHex: hex)
    }
    public static let ink = Color(red: 0.961, green: 0.961, blue: 0.969) // #F5F5F7
    public static let inkSecondary = Color.white.opacity(0.66)
    public static let inkTertiary = Color.white.opacity(0.42)
    public static let pillLight = Color(red: 0.941, green: 0.941, blue: 0.949, opacity: 0.95)
    public static let pillInk = Color(red: 0.043, green: 0.043, blue: 0.043) // #0B0B0B
    public static let hairline = Color.white.opacity(0.11)
    public static let imdbGold = Color(red: 0.961, green: 0.773, blue: 0.094) // #F5C518
}

public enum PolarRadii {
    public static let card: CGFloat = 12
    public static let badge: CGFloat = 6
    public static let pill: CGFloat = 999
    public static let sheet: CGFloat = 20
}

public enum PolarSpacing {
    public static let xxs: CGFloat = 4
    public static let xs: CGFloat = 8
    public static let sm: CGFloat = 12
    public static let md: CGFloat = 16
    public static let lg: CGFloat = 24
    public static let xl: CGFloat = 32
}

/// Applies iOS 26 Liquid Glass when available, falling back to `.ultraThinMaterial` + hairline on iOS 17–18,
/// and solid high-contrast surface when iOS Reduce Transparency is enabled.
public struct PolarGlassBackground<S: InsettableShape>: ViewModifier {
    private let shape: S
    private let interactive: Bool
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    public init(in shape: S, interactive: Bool = false) {
        self.shape = shape
        self.interactive = interactive
    }

    public func body(content: Content) -> some View {
        if reduceTransparency {
            content
                .background(PolarColors.surfaceElevated, in: shape)
                .overlay(shape.strokeBorder(PolarColors.hairline, lineWidth: 1))
        } else if #available(iOS 26.0, *) {
            if interactive {
                content.glassEffect(.regular.interactive(), in: shape)
            } else {
                content.glassEffect(.regular, in: shape)
            }
        } else {
            content
                .background(.ultraThinMaterial, in: shape)
                .overlay(shape.strokeBorder(PolarColors.hairline, lineWidth: 0.5))
        }
    }
}

public extension View {
    func polarGlass<S: InsettableShape>(in shape: S, interactive: Bool = false) -> some View {
        modifier(PolarGlassBackground(in: shape, interactive: interactive))
    }
}

/// Apple TV-style light pill primary CTA button with responsive press spring (respects Reduce Motion).
public struct PolarPrimaryPillButtonStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduceMotion

    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.polar(.subheadline, weight: .semibold))
            .foregroundStyle(PolarColors.pillInk)
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(PolarColors.pillLight, in: Capsule())
            .scaleEffect(!reduceMotion && configuration.isPressed ? 0.965 : 1.0)
            .opacity(configuration.isPressed ? 0.88 : 1.0)
            .animation(reduceMotion ? nil : .spring(response: 0.22, dampingFraction: 0.8), value: configuration.isPressed)
    }
}

/// Compact glass secondary pill / circle button style (respects Reduce Motion & Reduce Transparency).
public struct PolarGlassButtonStyle: ButtonStyle {
    private let isCircular: Bool
    @Environment(\.motionReduced) private var reduceMotion

    public init(circular: Bool = false) {
        self.isCircular = circular
    }

    public func makeBody(configuration: Configuration) -> some View {
        Group {
            if isCircular {
                configuration.label
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: 44, height: 44)
                    .polarGlass(in: Circle(), interactive: true)
            } else {
                configuration.label
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 11)
                    .polarGlass(in: Capsule(), interactive: true)
            }
        }
        .scaleEffect(!reduceMotion && configuration.isPressed ? 0.95 : 1.0)
        .animation(reduceMotion ? nil : .spring(response: 0.22, dampingFraction: 0.8), value: configuration.isPressed)
    }
}

/// Subtle animated loading skeleton placeholder (static when Reduce Motion is enabled).
public struct PolarSkeleton: View {
    private let cornerRadius: CGFloat
    @State private var pulse = false
    @Environment(\.motionReduced) private var reduceMotion

    public init(cornerRadius: CGFloat = PolarRadii.card) {
        self.cornerRadius = cornerRadius
    }

    public var body: some View {
        RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            .fill(PolarColors.surfaceElevated)
            .opacity(reduceMotion ? 0.72 : (pulse ? 0.45 : 0.85))
            .onAppear {
                guard !reduceMotion else { return }
                withAnimation(.easeInOut(duration: 0.95).repeatForever(autoreverses: true)) {
                    pulse = true
                }
            }
            .accessibilityHidden(true)
    }
}

/// Compact IMDb rating badge.
public struct ImdbRatingBadge: View {
    private let rating: String

    public init(rating: String) {
        self.rating = rating
    }

    @Environment(\.polarCardStyle) private var style

    /// The episode-ratings scale (`--rating-*`), for Settings → Color-Code Rating Badges.
    private static func scale(_ value: Double) -> (fill: Color, ink: Color) {
        switch value {
        case 9.7...: return (Color(red: 0.118, green: 0.608, blue: 0.941), .white)
        case 9..<9.7: return (Color(red: 0.094, green: 0.439, blue: 0.247), .white)
        case 8..<9: return (Color(red: 0.169, green: 0.690, blue: 0.357), .white)
        case 7..<8: return (Color(red: 0.949, green: 0.812, blue: 0.235), Color(white: 0.09))
        case 6..<7: return (Color(red: 0.941, green: 0.588, blue: 0.110), Color(white: 0.09))
        case 5..<6: return (Color(red: 0.851, green: 0.267, blue: 0.227), .white)
        default: return (Color(red: 0.424, green: 0.247, blue: 0.639), .white)
        }
    }

    public var body: some View {
        let colored = style.ratingColors ? Double(rating).map(Self.scale) : nil
        HStack(spacing: 3) {
            Image(systemName: "star.fill")
                .font(.polar(9, weight: .bold))
                .foregroundStyle(colored?.ink ?? PolarColors.imdbGold)
            Text(rating)
                .font(.polar(.caption2, weight: .bold).monospacedDigit())
                .foregroundStyle(colored?.ink ?? PolarColors.ink)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 3)
        .background(colored?.fill ?? Color.black.opacity(0.68), in: RoundedRectangle(cornerRadius: PolarRadii.badge, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.badge, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Rating \(rating)")
    }
}
