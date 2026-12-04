import SwiftUI
import UIKit

/// Curated Polarity accent preset matching `ACCENTS` in `src/lib/theme/themes.ts`.
public struct PolarAccentPreset: Identifiable, Hashable, Sendable {
    public let hex: String
    public let label: String
    public var id: String { hex }

    public init(hex: String, label: String) {
        self.hex = hex
        self.label = label
    }

    public var color: Color { Color(polarHex: hex) }
    public var foreground: Color { PolarColors.accentForeground(forHex: hex) }
    public var spectrum: [Color] { PolarColors.accentSpectrum(forHex: hex) }
}

/// Polarity's adaptive Light & Dark palette and semantic tokens, matching `src/styles/tokens.css`
/// and `src/lib/theme/themes.ts`.
public enum PolarColors {
    private static func adaptive(dark: UIColor, light: UIColor) -> Color {
        Color(UIColor { traits in
            traits.userInterfaceStyle == .light ? light : dark
        })
    }

    // MARK: - Adaptive Page & Surface Ramp (tokens.css `--tone-*`)

    /// Recessed surface below the page (`--tone-sunk`).
    public static let surfaceSunk = adaptive(
        dark: UIColor(red: 0.0, green: 0.0, blue: 0.0, alpha: 1),       // #000000
        light: UIColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1)       // #FFFFFF
    )

    /// Primary page canvas (true OLED `#000000` dark, `#F4F4F6` light).
    public static let canvas = adaptive(
        dark: UIColor(red: 0.0, green: 0.0, blue: 0.0, alpha: 1),       // #000000
        light: UIColor(red: 0.957, green: 0.957, blue: 0.965, alpha: 1) // #F4F4F6
    )

    /// Raised card / grouped surface (`#0B0B0D` dark, `#FFFFFF` light).
    public static let surface = adaptive(
        dark: UIColor(red: 0.043, green: 0.043, blue: 0.051, alpha: 1), // #0B0B0D
        light: UIColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1)       // #FFFFFF
    )

    /// Elevated floating / popover / skeleton surface (`#141416` dark, `#E6E6EB` light).
    public static let surfaceElevated = adaptive(
        dark: UIColor(red: 0.078, green: 0.078, blue: 0.086, alpha: 1), // #141416
        light: UIColor(red: 0.902, green: 0.902, blue: 0.922, alpha: 1) // #E6E6EB
    )

    // MARK: - Adaptive Ink & Hairlines

    /// Primary text ink (`#F5F5F7` dark, `#1D1D1F` light).
    public static let ink = adaptive(
        dark: UIColor(red: 0.961, green: 0.961, blue: 0.969, alpha: 1), // #F5F5F7
        light: UIColor(red: 0.114, green: 0.114, blue: 0.122, alpha: 1) // #1D1D1F
    )

    /// Secondary text ink (`--text-2`).
    public static let inkSecondary = adaptive(
        dark: UIColor(red: 0.961, green: 0.961, blue: 0.969, alpha: 0.70),
        light: UIColor(red: 0.114, green: 0.114, blue: 0.122, alpha: 0.68)
    )

    /// Tertiary / muted text ink (`--text-3`).
    public static let inkTertiary = adaptive(
        dark: UIColor(red: 0.961, green: 0.961, blue: 0.969, alpha: 0.48),
        light: UIColor(red: 0.114, green: 0.114, blue: 0.122, alpha: 0.46)
    )

    /// Primary action pill fill (`--pill-light`): near-white in dark mode, near-black in light mode.
    public static let pillLight = adaptive(
        dark: UIColor(red: 0.941, green: 0.941, blue: 0.949, alpha: 0.95),
        light: UIColor(red: 0.114, green: 0.114, blue: 0.122, alpha: 0.94)
    )

    /// Text ink on `pillLight` (`--text-on-light`): near-black in dark mode, white in light mode.
    public static let pillInk = adaptive(
        dark: UIColor(red: 0.043, green: 0.043, blue: 0.043, alpha: 1), // #0B0B0B
        light: UIColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1)       // #FFFFFF
    )

    /// Subtle hairline border (`--hairline`).
    public static let hairline = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.08),
        light: UIColor(white: 0.0, alpha: 0.09)
    )

    /// Stronger hairline border (`--hairline-strong`).
    public static let hairlineStrong = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.15),
        light: UIColor(white: 0.0, alpha: 0.16)
    )

    /// Glass edge highlight (`--glass-edge`).
    public static let glassEdge = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.14),
        light: UIColor(white: 0.0, alpha: 0.10)
    )

    // MARK: - Adaptive Ink Fills (`--fill-1` .. `--fill-4`)

    public static let fill1 = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.035),
        light: UIColor(white: 0.0, alpha: 0.04)
    )
    public static let fill2 = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.06),
        light: UIColor(white: 0.0, alpha: 0.06)
    )
    public static let fill3 = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.095),
        light: UIColor(white: 0.0, alpha: 0.10)
    )
    public static let fill4 = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.15),
        light: UIColor(white: 0.0, alpha: 0.14)
    )

    // MARK: - Artwork-Pinned Dark Tokens (`.scheme-dark` in tokens.css)
    // Always light-on-dark regardless of system color scheme, for overlays on posters, backdrops & video.

    public static let onArtworkCanvas = Color(red: 0.0, green: 0.0, blue: 0.0)       // #000000
    public static let onArtworkInk = Color(red: 0.961, green: 0.961, blue: 0.969)    // #F5F5F7
    public static let onArtworkSecondary = Color.white.opacity(0.72)
    public static let onArtworkTertiary = Color.white.opacity(0.48)
    public static let onArtworkFill = Color.white.opacity(0.14)
    public static let onArtworkScrim = Color.black.opacity(0.68)
    public static let onArtworkHairline = Color.white.opacity(0.16)
    public static let onArtworkPillLight = Color(red: 0.941, green: 0.941, blue: 0.949, opacity: 0.95)
    public static let onArtworkPillInk = Color(red: 0.043, green: 0.043, blue: 0.043)

    // MARK: - Semantic Status Colors

    public static let imdbGold = Color(red: 0.961, green: 0.773, blue: 0.094) // #F5C518
    public static let online = Color(red: 0.188, green: 0.820, blue: 0.345)   // #30D158

    public static let danger = adaptive(
        dark: UIColor(red: 1.0, green: 0.420, blue: 0.369, alpha: 1),  // #FF6B5E
        light: UIColor(red: 0.843, green: 0.0, blue: 0.082, alpha: 1)  // #D70015
    )

    public static let good = adaptive(
        dark: UIColor(red: 0.369, green: 0.827, blue: 0.604, alpha: 1), // #5ED39A
        light: UIColor(red: 0.141, green: 0.541, blue: 0.239, alpha: 1) // #248A3D
    )

    public static let warning = adaptive(
        dark: UIColor(red: 1.0, green: 0.624, blue: 0.039, alpha: 1),   // #FF9F0A
        light: UIColor(red: 0.788, green: 0.478, blue: 0.0, alpha: 1)   // #C97A00
    )

    // MARK: - Accent System (`src/lib/theme/themes.ts`)

    public static let defaultAccentHex = "#5E5CE6"

    /// All 10 curated Polarity accents matching `ACCENTS` in `src/lib/theme/themes.ts`.
    public static let accents: [PolarAccentPreset] = [
        PolarAccentPreset(hex: "#5E5CE6", label: "Indigo"),
        PolarAccentPreset(hex: "#0A84FF", label: "Blue"),
        PolarAccentPreset(hex: "#64D2FF", label: "Teal"),
        PolarAccentPreset(hex: "#30D158", label: "Green"),
        PolarAccentPreset(hex: "#FFD60A", label: "Yellow"),
        PolarAccentPreset(hex: "#FF9F0A", label: "Orange"),
        PolarAccentPreset(hex: "#FF453A", label: "Red"),
        PolarAccentPreset(hex: "#FF375F", label: "Pink"),
        PolarAccentPreset(hex: "#BF5AF2", label: "Purple"),
        PolarAccentPreset(hex: "#8E8E93", label: "Graphite"),
    ]

    /// Legacy theme id -> accent hex mapping for synced desktop settings.
    private static let legacyThemeAccents: [String: String] = [
        "polar": "#5E5CE6",
        "oled": "#5E5CE6",
        "graphite": "#8E8E93",
        "midnight": "#0A84FF",
        "iris": "#BF5AF2",
        "rose": "#FF375F",
        "ember": "#FF9F0A",
        "dune": "#E3B26A",
        "grove": "#30D158",
        "moss": "#A3C44A",
        "tide": "#64D2FF",
        "ink": "#FF6B5E",
    ]

    private static let curatedSpectra: [String: (String, String, String)] = [
        "#5E5CE6": ("#4F7BFF", "#6E6BFF", "#A47BFF"),
        "#7C6BFF": ("#5B6EFF", "#7C6BFF", "#A87BFF"),
        "#0A84FF": ("#1EC8FF", "#0A84FF", "#637BFF"),
        "#64D2FF": ("#22D3EE", "#64D2FF", "#38BDF8"),
        "#30D158": ("#059669", "#30D158", "#34D399"),
        "#FFD60A": ("#F59E0B", "#FFD60A", "#FDE047"),
        "#FF9F0A": ("#F97316", "#FF9F0A", "#FBBF24"),
        "#FF453A": ("#F43F5E", "#FF453A", "#FB7185"),
        "#FF375F": ("#D946EF", "#FF375F", "#FB7185"),
        "#BF5AF2": ("#818CF8", "#BF5AF2", "#E879F9"),
        "#8E8E93": ("#64748B", "#94A3B8", "#CBD5E1"),
    ]

    /// Settings → Appearance → Accent (kept current by `AppModel`).
    public static var accent: Color { accentStorage }
    public static var accentHex: String { accentHexStorage }
    public static var accentForeground: Color { accentForeground(forHex: accentHexStorage) }
    public static var accentSpectrum: [Color] { accentSpectrum(forHex: accentHexStorage) }

    nonisolated(unsafe) static var accentStorage = Color(red: 0.369, green: 0.361, blue: 0.902) // #5E5CE6
    nonisolated(unsafe) static var accentHexStorage = "#5E5CE6"

    public static func applyAccent(_ hex: String) {
        let normalized = isValidHex(hex) ? hex.uppercased() : defaultAccentHex
        accentHexStorage = normalized
        accentStorage = Color(polarHex: normalized)
    }

    /// Resolves an accent hex from synced theme/accent settings (`resolveAccent` in `themes.ts`).
    public static func resolveAccent(theme: String?, accentColor: String?) -> String {
        if theme == "accent", let accentColor, isValidHex(accentColor) {
            return accentColor.uppercased()
        }
        if let theme, let mapped = legacyThemeAccents[theme.lowercased()] {
            return mapped
        }
        if let accentColor, isValidHex(accentColor) {
            return accentColor.uppercased()
        }
        return defaultAccentHex
    }

    /// Readable ink on an accent fill: `#0B0B0B` on bright accents (yellow, teal), white otherwise.
    public static func accentForeground(forHex hex: String) -> Color {
        guard let (r, g, b) = rgbChannels(hex) else { return .white }
        let luma = (0.299 * Double(r) + 0.587 * Double(g) + 0.114 * Double(b)) / 255.0
        return luma > 0.62 ? Color(red: 0.043, green: 0.043, blue: 0.043) : .white
    }

    /// Analogous 3-stop optical spectrum `[cool, mid, bright]` matching `accentSpectrum` in `themes.ts`.
    public static func accentSpectrum(forHex hex: String) -> [Color] {
        let key = hex.uppercased()
        if let triple = curatedSpectra[key] {
            return [Color(polarHex: triple.0), Color(polarHex: triple.1), Color(polarHex: triple.2)]
        }
        guard let (r8, g8, b8) = rgbChannels(hex) else {
            let fallback = curatedSpectra[defaultAccentHex]!
            return [Color(polarHex: fallback.0), Color(polarHex: fallback.1), Color(polarHex: fallback.2)]
        }
        let (h, s, l) = rgbToHsl(Double(r8) / 255.0, Double(g8) / 255.0, Double(b8) / 255.0)
        if s < 0.14 {
            let graphite = curatedSpectra["#8E8E93"]!
            return [Color(polarHex: graphite.0), Color(polarHex: graphite.1), Color(polarHex: graphite.2)]
        }
        let sat = min(0.92, max(0.68, s))
        let midL = min(0.62, max(0.50, l))
        var h1 = h - 18
        var h3 = h + 18
        if h >= 82 && h <= 168 {
            let base = max(138, h)
            h1 = base + 12
            h3 = base + 26
        } else if h >= 40 && h < 82 {
            h1 = max(28, h - 14)
            h3 = min(54, h + 4)
        } else if h >= 315 || h < 12 {
            h1 = h - 22
            h3 = h + 10
        }
        return [
            colorFromHsl(h1, sat, max(0.44, midL - 0.04)),
            colorFromHsl(h, sat, midL),
            colorFromHsl(h3, sat, min(0.68, midL + 0.08)),
        ]
    }

    public static func isValidHex(_ hex: String) -> Bool {
        let trimmed = hex.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count == 7, trimmed.first == "#" else { return false }
        return trimmed.dropFirst().allSatisfy { $0.isHexDigit }
    }

    static func rgbChannels(_ hex: String) -> (Int, Int, Int)? {
        let cleaned = hex.trimmingCharacters(in: CharacterSet(charactersIn: "# "))
        guard cleaned.count == 6, let n = UInt64(cleaned, radix: 16) else { return nil }
        return (Int((n >> 16) & 0xFF), Int((n >> 8) & 0xFF), Int(n & 0xFF))
    }

    private static func rgbToHsl(_ r: Double, _ g: Double, _ b: Double) -> (Double, Double, Double) {
        let hi = max(r, max(g, b))
        let lo = min(r, min(g, b))
        let l = (hi + lo) * 0.5
        if hi == lo { return (0, 0, l) }
        let d = hi - lo
        let s = l > 0.5 ? d / (2.0 - hi - lo) : d / (hi + lo)
        var h: Double
        if hi == r {
            h = (g - b) / d + (g < b ? 6 : 0)
        } else if hi == g {
            h = (b - r) / d + 2
        } else {
            h = (r - g) / d + 4
        }
        return (h * 60.0, s, l)
    }

    private static func colorFromHsl(_ h: Double, _ s: Double, _ l: Double) -> Color {
        let hue = ((h.truncatingRemainder(dividingBy: 360)) + 360).truncatingRemainder(dividingBy: 360)
        let c = (1.0 - abs(2.0 * l - 1.0)) * s
        let hp = hue / 60.0
        let x = c * (1.0 - abs(hp.truncatingRemainder(dividingBy: 2.0) - 1.0))
        let m = l - c * 0.5
        let (r1, g1, b1): (Double, Double, Double) = switch hp {
        case 0..<1: (c, x, 0)
        case 1..<2: (x, c, 0)
        case 2..<3: (0, c, x)
        case 3..<4: (0, x, c)
        case 4..<5: (x, 0, c)
        default: (c, 0, x)
        }
        return Color(red: r1 + m, green: g1 + m, blue: b1 + m)
    }
}

public enum PolarRadii {
    public static let poster: CGFloat = 6
    public static let card: CGFloat = 12
    public static let hero: CGFloat = 14
    public static let chip: CGFloat = 11
    public static let badge: CGFloat = 6
    public static let pill: CGFloat = 999
    public static let sheet: CGFloat = 20

    /// Concentric inner radius for a nested surface inset by `inset` points inside an `outer` radius.
    public static func concentric(outer: CGFloat, inset: CGFloat) -> CGFloat {
        max(4, outer - inset)
    }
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
    private let onArtwork: Bool
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorScheme) private var colorScheme

    public init(in shape: S, interactive: Bool = false, onArtwork: Bool = false) {
        self.shape = shape
        self.interactive = interactive
        self.onArtwork = onArtwork
    }

    public func body(content: Content) -> some View {
        let stroke = onArtwork ? PolarColors.onArtworkHairline : PolarColors.glassEdge
        if reduceTransparency {
            content
                .background(onArtwork ? PolarColors.onArtworkCanvas.opacity(0.94) : PolarColors.surfaceElevated, in: shape)
                .overlay(shape.strokeBorder(stroke, lineWidth: 1))
        } else {
            #if os(iOS)
            if #available(iOS 26.0, *) {
                if interactive {
                    content.glassEffect(.regular.interactive(), in: shape)
                } else {
                    content.glassEffect(.regular, in: shape)
                }
            } else {
                materialFallback(content, stroke: stroke)
            }
            #else
            materialFallback(content, stroke: stroke)
            #endif
        }
    }

    private func materialFallback(_ content: Content, stroke: Color) -> some View {
        content
            .background {
                shape.fill(.ultraThinMaterial)
                    .overlay {
                        if onArtwork || colorScheme == .dark {
                            shape.fill(Color.black.opacity(0.45))
                        }
                    }
            }
            .overlay(shape.strokeBorder(stroke, lineWidth: 0.5))
    }
}

public extension View {
    func polarGlass<S: InsettableShape>(in shape: S, interactive: Bool = false, onArtwork: Bool = false) -> some View {
        modifier(PolarGlassBackground(in: shape, interactive: interactive, onArtwork: onArtwork))
    }

    /// Replaces iOS's washed-out `#1C1C1E` grouped list gray with true OLED `#000000` canvas
    /// and deep `#0B0B0D` grouped rows in Dark Mode (preserving `#F4F4F6`/`#FFFFFF` in Light Mode).
    func polarGroupedList() -> some View {
        #if os(tvOS)
        self
            .background(PolarColors.canvas.ignoresSafeArea())
            .listRowBackground(PolarColors.surface)
        #else
        self
            .scrollContentBackground(.hidden)
            .background(PolarColors.canvas.ignoresSafeArea())
            .listRowBackground(PolarColors.surface)
        #endif
    }

    /// Explicit deep `#0B0B0D` grouped list row background (`#FFFFFF` in Light Mode).
    func polarGroupedRow() -> some View {
        listRowBackground(PolarColors.surface)
    }
}

/// Apple TV-style primary optical pill CTA button with responsive press spring (respects Reduce Motion).
/// Set `onArtwork: true` when placing on dark poster/hero artwork so the pill stays bright in Light Mode.
public struct PolarPrimaryPillButtonStyle: ButtonStyle {
    private let onArtwork: Bool
    @Environment(\.motionReduced) private var reduceMotion

    public init(onArtwork: Bool = false) {
        self.onArtwork = onArtwork
    }

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.polar(.subheadline, weight: .semibold))
            .foregroundStyle(onArtwork ? PolarColors.onArtworkPillInk : PolarColors.pillInk)
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .frame(minHeight: 44)
            .background(onArtwork ? PolarColors.onArtworkPillLight : PolarColors.pillLight, in: Capsule())
            .scaleEffect(!reduceMotion && configuration.isPressed ? 0.965 : 1.0)
            .opacity(configuration.isPressed ? 0.88 : 1.0)
            .animation(reduceMotion ? nil : .spring(response: 0.22, dampingFraction: 0.8), value: configuration.isPressed)
    }
}

/// Accent-filled primary optical pill CTA button with automatic WCAG-contrast foreground ink.
public struct PolarAccentPillButtonStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarAccentHex) private var accentHex

    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.polar(.subheadline, weight: .semibold))
            .foregroundStyle(PolarColors.accentForeground(forHex: accentHex))
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .frame(minHeight: 44)
            .background(accent, in: Capsule())
            .scaleEffect(!reduceMotion && configuration.isPressed ? 0.965 : 1.0)
            .opacity(configuration.isPressed ? 0.88 : 1.0)
            .animation(reduceMotion ? nil : .spring(response: 0.22, dampingFraction: 0.8), value: configuration.isPressed)
    }
}

/// Compact glass secondary pill / circle button style (respects Reduce Motion & Reduce Transparency).
public struct PolarGlassButtonStyle: ButtonStyle {
    private let isCircular: Bool
    private let onArtwork: Bool
    @Environment(\.motionReduced) private var reduceMotion

    public init(circular: Bool = false, onArtwork: Bool = false) {
        self.isCircular = circular
        self.onArtwork = onArtwork
    }

    public func makeBody(configuration: Configuration) -> some View {
        let fg = onArtwork ? PolarColors.onArtworkInk : PolarColors.ink
        Group {
            if isCircular {
                configuration.label
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(fg)
                    .frame(width: 44, height: 44)
                    .polarGlass(in: Circle(), interactive: true, onArtwork: onArtwork)
            } else {
                configuration.label
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(fg)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 11)
                    .frame(minHeight: 44)
                    .polarGlass(in: Capsule(), interactive: true, onArtwork: onArtwork)
            }
        }
        .scaleEffect(!reduceMotion && configuration.isPressed ? 0.95 : 1.0)
        .animation(reduceMotion ? nil : .spring(response: 0.22, dampingFraction: 0.8), value: configuration.isPressed)
    }
}

/// 44pt filter chip button style matching `.ph-chip` in `src/styles/phone.css`.
public struct PolarChipButtonStyle: ButtonStyle {
    private let selected: Bool
    @Environment(\.motionReduced) private var reduceMotion

    public init(selected: Bool = false) {
        self.selected = selected
    }

    public func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.chip, style: .continuous)
        configuration.label
            .font(.polar(.subheadline, weight: .semibold))
            .foregroundStyle(PolarColors.ink)
            .padding(.horizontal, 15)
            .frame(minHeight: 44)
            .background(selected ? PolarColors.fill4 : PolarColors.fill3, in: shape)
            .overlay(
                shape.strokeBorder(
                    selected ? PolarColors.ink.opacity(0.55) : PolarColors.hairline,
                    lineWidth: selected ? 1.2 : 1
                )
            )
            .scaleEffect(!reduceMotion && configuration.isPressed ? 0.96 : 1.0)
            .opacity(configuration.isPressed ? 0.82 : 1.0)
            .animation(reduceMotion ? nil : PolarMotion.quick, value: configuration.isPressed)
    }
}

/// Animated shimmer loading skeleton placeholder (static low-contrast block when Reduce Motion is enabled).
public struct PolarSkeleton: View {
    private let cornerRadius: CGFloat
    @State private var phase: CGFloat = -1
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme

    public init(cornerRadius: CGFloat = PolarRadii.card) {
        self.cornerRadius = cornerRadius
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        let highlight = colorScheme == .light ? Color.white.opacity(0.65) : Color.white.opacity(0.07)
        shape
            .fill(PolarColors.surfaceElevated)
            .overlay {
                if !reduceMotion {
                    GeometryReader { geo in
                        let band = max(geo.size.width * 0.75, 110)
                        LinearGradient(
                            stops: [
                                .init(color: .clear, location: 0),
                                .init(color: highlight, location: 0.5),
                                .init(color: .clear, location: 1),
                            ],
                            startPoint: .topLeading,
                            endPoint: .bottomTrailing
                        )
                        .frame(width: band, height: max(geo.size.height * 1.4, 40))
                        .offset(x: phase * (geo.size.width + band) - band * 0.5)
                    }
                    .allowsHitTesting(false)
                }
            }
            .clipShape(shape)
            .task(id: reduceMotion) {
                guard !reduceMotion else {
                    phase = -1
                    return
                }
                phase = -1
                withAnimation(.linear(duration: 1.35).repeatForever(autoreverses: false)) {
                    phase = 1.25
                }
            }
            .accessibilityHidden(true)
    }
}

/// Horizontal poster shelf loading skeleton matching `PosterCard` geometry.
public struct PolarPosterRowSkeleton: View {
    private let count: Int
    private let showTitle: Bool
    @Environment(\.polarCardStyle) private var style

    public init(count: Int = 5, showTitle: Bool = true) {
        self.count = count
        self.showTitle = showTitle
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if showTitle {
                PolarSkeleton(cornerRadius: 6)
                    .frame(width: 140, height: 18)
                    .padding(.horizontal, PolarSpacing.sm)
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: PolarSpacing.xs) {
                    ForEach(0..<count, id: \.self) { _ in
                        VStack(alignment: .leading, spacing: 6) {
                            PolarSkeleton(cornerRadius: PolarRadii.poster)
                                .frame(width: style.posterWidth, height: style.posterWidth * 1.5)
                            if style.showTitles {
                                PolarSkeleton(cornerRadius: 4)
                                    .frame(width: style.posterWidth * 0.78, height: 11)
                            }
                        }
                    }
                }
                .padding(.horizontal, PolarSpacing.sm)
            }
            .scrollDisabled(true)
        }
        .accessibilityHidden(true)
    }
}

/// Adaptive poster grid loading skeleton for Discover, Search, Anime Browse & Library.
public struct PolarCardGridSkeleton: View {
    private let count: Int
    private let minItemWidth: CGFloat

    public init(count: Int = 9, minItemWidth: CGFloat = 108) {
        self.count = count
        self.minItemWidth = minItemWidth
    }

    public var body: some View {
        let columns = [GridItem(.adaptive(minimum: minItemWidth, maximum: 170), spacing: PolarSpacing.sm)]
        LazyVGrid(columns: columns, spacing: PolarSpacing.md) {
            ForEach(0..<count, id: \.self) { _ in
                VStack(alignment: .leading, spacing: 6) {
                    PolarSkeleton(cornerRadius: PolarRadii.poster)
                        .aspectRatio(2.0 / 3.0, contentMode: .fit)
                    PolarSkeleton(cornerRadius: 4)
                        .frame(height: 11)
                        .padding(.trailing, 24)
                }
            }
        }
        .accessibilityHidden(true)
    }
}

/// Compact IMDb rating badge (always readable over artwork in both Light and Dark Mode).
public struct ImdbRatingBadge: View {
    private let rating: String

    public init(rating: String) {
        self.rating = rating
    }

    @Environment(\.polarCardStyle) private var style

    /// The episode-ratings scale (`--rating-*`), for Settings → Color-Code Rating Badges.
    public static func scale(_ value: Double) -> (fill: Color, ink: Color) {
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
                .foregroundStyle(colored?.ink ?? PolarColors.onArtworkInk)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 3)
        .background(colored?.fill ?? PolarColors.onArtworkScrim, in: RoundedRectangle(cornerRadius: PolarRadii.badge, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.badge, style: .continuous)
                .strokeBorder(PolarColors.onArtworkHairline, lineWidth: 0.5)
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Rating \(rating)")
    }
}
