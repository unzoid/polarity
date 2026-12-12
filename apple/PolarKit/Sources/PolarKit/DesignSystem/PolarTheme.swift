import QuartzCore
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

/// Polarity's adaptive Light & Dark palette and semantic tokens, matching `src/styles/tokens.css`,
/// `src/desk/title-family.css`, and `src/lib/theme/themes.ts`.
public enum PolarColors {
    private static func adaptive(
        dark: UIColor,
        light: UIColor,
        darkHighContrast: UIColor? = nil,
        lightHighContrast: UIColor? = nil
    ) -> Color {
        Color(UIColor { traits in
            let isLight = traits.userInterfaceStyle == .light
            #if os(iOS)
            if traits.accessibilityContrast == .high {
                if isLight, let lightHighContrast { return lightHighContrast }
                if !isLight, let darkHighContrast { return darkHighContrast }
            }
            #else
            _ = (darkHighContrast, lightHighContrast)
            #endif
            return isLight ? light : dark
        })
    }

    // MARK: - Adaptive Page & Surface Ramp (tokens.css `--tone-*` & title-family.css `--fam-*`)

    /// Recessed surface below the page (`--tone-sunk`).
    public static let surfaceSunk = adaptive(
        dark: UIColor(red: 0.0, green: 0.0, blue: 0.0, alpha: 1),       // #000000
        light: UIColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1)       // #FFFFFF
    )

    /// Primary page canvas (`#0A0A0A` dark matching desktop `--bg`, `#F4F4F6` light).
    public static let canvas = adaptive(
        dark: UIColor(red: 10.0 / 255.0, green: 10.0 / 255.0, blue: 10.0 / 255.0, alpha: 1),   // #0A0A0A
        light: UIColor(red: 244.0 / 255.0, green: 244.0 / 255.0, blue: 246.0 / 255.0, alpha: 1) // #F4F4F6
    )

    /// Detail / Title Drawer full-bleed page surface (`--fam-page`: `#000000` dark, `#FFFFFF` light).
    public static let titlePage = adaptive(
        dark: UIColor(red: 0.0, green: 0.0, blue: 0.0, alpha: 1),       // #000000
        light: UIColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1)       // #FFFFFF
    )

    /// Detail / Title Drawer grouped metadata card (`--fam-card`: `#141416` dark, `#F4F4F6` light).
    public static let titleCard = adaptive(
        dark: UIColor(red: 20.0 / 255.0, green: 20.0 / 255.0, blue: 22.0 / 255.0, alpha: 1),   // #141416
        light: UIColor(red: 244.0 / 255.0, green: 244.0 / 255.0, blue: 246.0 / 255.0, alpha: 1) // #F4F4F6
    )

    /// Detail / Title Drawer interactive control fill (`--fam-fill`: `#1D1D20` dark, `#EDEDF0` light).
    public static let titleFill = adaptive(
        dark: UIColor(red: 29.0 / 255.0, green: 29.0 / 255.0, blue: 32.0 / 255.0, alpha: 1),   // #1D1D20
        light: UIColor(red: 237.0 / 255.0, green: 237.0 / 255.0, blue: 240.0 / 255.0, alpha: 1) // #EDEDF0
    )

    /// Raised card / grouped list row surface (`#141414` dark, `#FFFFFF` light).
    public static let surface = adaptive(
        dark: UIColor(red: 20.0 / 255.0, green: 20.0 / 255.0, blue: 20.0 / 255.0, alpha: 1),   // #141414
        light: UIColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1)                                // #FFFFFF
    )

    /// Elevated floating / popover / skeleton surface (`#1C1C1C` dark, `#E6E6EB` light).
    public static let surfaceElevated = adaptive(
        dark: UIColor(red: 28.0 / 255.0, green: 28.0 / 255.0, blue: 28.0 / 255.0, alpha: 1),   // #1C1C1C
        light: UIColor(red: 230.0 / 255.0, green: 230.0 / 255.0, blue: 235.0 / 255.0, alpha: 1) // #E6E6EB
    )

    /// Sheet / modal presentation surface (`#191919` dark, `#F8F8F9` light).
    public static let sheet = adaptive(
        dark: UIColor(red: 25.0 / 255.0, green: 25.0 / 255.0, blue: 25.0 / 255.0, alpha: 1),   // #191919
        light: UIColor(red: 248.0 / 255.0, green: 248.0 / 255.0, blue: 249.0 / 255.0, alpha: 1) // #F8F8F9
    )

    // MARK: - Adaptive Ink & Hairlines

    /// Primary text ink (`#F5F5F7` dark, `#1D1D1F` light).
    public static let ink = adaptive(
        dark: UIColor(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0, alpha: 1), // #F5F5F7
        light: UIColor(red: 29.0 / 255.0, green: 29.0 / 255.0, blue: 31.0 / 255.0, alpha: 1)    // #1D1D1F
    )

    /// Secondary text ink (`--text-2`: α 0.70, boosted to 0.88 under Increase Contrast).
    public static let inkSecondary = adaptive(
        dark: UIColor(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0, alpha: 0.70),
        light: UIColor(red: 29.0 / 255.0, green: 29.0 / 255.0, blue: 31.0 / 255.0, alpha: 0.70),
        darkHighContrast: UIColor(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0, alpha: 0.88),
        lightHighContrast: UIColor(red: 29.0 / 255.0, green: 29.0 / 255.0, blue: 31.0 / 255.0, alpha: 0.88)
    )

    /// Tertiary / muted text ink (`--text-3`: α 0.50, boosted to 0.72 under Increase Contrast).
    public static let inkTertiary = adaptive(
        dark: UIColor(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0, alpha: 0.50),
        light: UIColor(red: 29.0 / 255.0, green: 29.0 / 255.0, blue: 31.0 / 255.0, alpha: 0.50),
        darkHighContrast: UIColor(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0, alpha: 0.72),
        lightHighContrast: UIColor(red: 29.0 / 255.0, green: 29.0 / 255.0, blue: 31.0 / 255.0, alpha: 0.72)
    )

    /// Primary action pill fill (`--pill-light`): `rgb(240,240,242,.94)` dark, `rgb(29,29,31,.92)` light.
    public static let pillLight = adaptive(
        dark: UIColor(red: 240.0 / 255.0, green: 240.0 / 255.0, blue: 242.0 / 255.0, alpha: 0.94),
        light: UIColor(red: 29.0 / 255.0, green: 29.0 / 255.0, blue: 31.0 / 255.0, alpha: 0.92)
    )

    /// Text ink on `pillLight` (`--text-on-light`): `#0B0B0B` dark, `#FFFFFF` light.
    public static let pillInk = adaptive(
        dark: UIColor(red: 11.0 / 255.0, green: 11.0 / 255.0, blue: 11.0 / 255.0, alpha: 1), // #0B0B0B
        light: UIColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1)                            // #FFFFFF
    )

    /// Bright neutral scrubber / progress bar fill (`--progress`: `#F5F5F7`).
    public static let progress = Color(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0)

    /// Subtle hairline border (`--hairline`: α 0.08, boosted to 0.30 under Increase Contrast).
    public static let hairline = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.08),
        light: UIColor(white: 0.0, alpha: 0.08),
        darkHighContrast: UIColor(white: 1.0, alpha: 0.30),
        lightHighContrast: UIColor(white: 0.0, alpha: 0.30)
    )

    /// Stronger hairline border (`--hairline-strong`: α 0.16, boosted to 0.45 under Increase Contrast).
    public static let hairlineStrong = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.16),
        light: UIColor(white: 0.0, alpha: 0.16),
        darkHighContrast: UIColor(white: 1.0, alpha: 0.45),
        lightHighContrast: UIColor(white: 0.0, alpha: 0.45)
    )

    /// Glass edge highlight (`--glass-edge`: α 0.11, boosted to 0.45 under Increase Contrast).
    public static let glassEdge = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.11),
        light: UIColor(white: 0.0, alpha: 0.11),
        darkHighContrast: UIColor(white: 1.0, alpha: 0.45),
        lightHighContrast: UIColor(white: 0.0, alpha: 0.45)
    )

    // MARK: - Adaptive Ink Fills (`--fill-1` .. `--fill-4`)

    public static let fill1 = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.04),
        light: UIColor(white: 0.0, alpha: 0.04)
    )
    public static let fill2 = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.06),
        light: UIColor(white: 0.0, alpha: 0.06)
    )
    public static let fill3 = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.10),
        light: UIColor(white: 0.0, alpha: 0.10)
    )
    public static let fill4 = adaptive(
        dark: UIColor(white: 1.0, alpha: 0.14),
        light: UIColor(white: 0.0, alpha: 0.14)
    )

    // MARK: - Artwork-Pinned Dark Tokens (`.scheme-dark` in tokens.css)
    // Always light-on-dark regardless of system color scheme, for overlays on posters, backdrops & video.

    public static let onArtworkCanvas = Color(red: 0.0, green: 0.0, blue: 0.0)                      // #000000
    public static let onArtworkInk = Color(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0) // #F5F5F7
    public static let onArtworkSecondary = Color.white.opacity(0.72)
    public static let onArtworkTertiary = Color.white.opacity(0.50)
    public static let onArtworkFill = Color.white.opacity(0.14)
    public static let onArtworkScrim = Color.black.opacity(0.68)
    public static let onArtworkHairline = Color.white.opacity(0.16)
    public static let onArtworkPillLight = Color(red: 240.0 / 255.0, green: 240.0 / 255.0, blue: 242.0 / 255.0, opacity: 0.94)
    public static let onArtworkPillInk = Color(red: 11.0 / 255.0, green: 11.0 / 255.0, blue: 11.0 / 255.0)

    // MARK: - Semantic Status Colors

    public static let imdbGold = Color(red: 245.0 / 255.0, green: 197.0 / 255.0, blue: 24.0 / 255.0) // #F5C518
    public static let online = Color(red: 48.0 / 255.0, green: 209.0 / 255.0, blue: 88.0 / 255.0)    // #30D158

    public static let danger = adaptive(
        dark: UIColor(red: 1.0, green: 107.0 / 255.0, blue: 94.0 / 255.0, alpha: 1),    // #FF6B5E
        light: UIColor(red: 215.0 / 255.0, green: 0.0, blue: 21.0 / 255.0, alpha: 1)    // #D70015
    )

    public static let good = adaptive(
        dark: UIColor(red: 94.0 / 255.0, green: 211.0 / 255.0, blue: 154.0 / 255.0, alpha: 1), // #5ED39A
        light: UIColor(red: 36.0 / 255.0, green: 138.0 / 255.0, blue: 61.0 / 255.0, alpha: 1)  // #248A3D
    )

    public static let warning = adaptive(
        dark: UIColor(red: 1.0, green: 159.0 / 255.0, blue: 10.0 / 255.0, alpha: 1),   // #FF9F0A
        light: UIColor(red: 201.0 / 255.0, green: 122.0 / 255.0, blue: 0.0, alpha: 1)  // #C97A00
    )

    // MARK: - Accent System (`src/lib/theme/themes.ts`)

    public static let defaultAccentHex = "#5E5CE6"

    private static let legacyDefaultAccentHex = "#0A84FF"
    private static let beforeThemes: Set<String> = ["dark", "black"]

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

    nonisolated(unsafe) static var accentStorage = Color(red: 94.0 / 255.0, green: 92.0 / 255.0, blue: 230.0 / 255.0) // #5E5CE6
    nonisolated(unsafe) static var accentHexStorage = "#5E5CE6"

    public static func applyAccent(_ hex: String) {
        let normalized = isValidHex(hex) ? hex.uppercased() : defaultAccentHex
        accentHexStorage = normalized
        accentStorage = Color(polarHex: normalized)
    }

    /// Resolves an accent hex from synced theme/accent settings (`resolveAccent` in `src/lib/theme/themes.ts`).
    /// Migrates pre-rebrand themes (`"dark"`, `"black"`) and the legacy default accent (`"#0A84FF"`)
    /// to Polarity Indigo (`"#5E5CE6"`), while honoring explicit `"accent"` selections and custom accents.
    public static func resolveAccent(theme: String?, accentColor: String?) -> String {
        let normalizedTheme = theme?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let normalizedAccent = accentColor.flatMap { isValidHex($0) ? $0.trimmingCharacters(in: .whitespacesAndNewlines).uppercased() : nil }

        if normalizedTheme == "accent" {
            return normalizedAccent ?? defaultAccentHex
        }
        if let normalizedTheme, let mapped = legacyThemeAccents[normalizedTheme] {
            return mapped
        }
        if let normalizedTheme, beforeThemes.contains(normalizedTheme) {
            if let normalizedAccent, normalizedAccent != legacyDefaultAccentHex {
                return normalizedAccent
            }
            return defaultAccentHex
        }
        if let normalizedAccent, normalizedAccent != legacyDefaultAccentHex {
            return normalizedAccent
        }
        return defaultAccentHex
    }

    /// Readable ink on an accent fill: `#0B0B0B` on bright accents (yellow, teal), white otherwise.
    public static func accentForeground(forHex hex: String) -> Color {
        guard let (r, g, b) = rgbChannels(hex) else { return .white }
        let luma = (0.299 * Double(r) + 0.587 * Double(g) + 0.114 * Double(b)) / 255.0
        return luma > 0.62 ? Color(red: 11.0 / 255.0, green: 11.0 / 255.0, blue: 11.0 / 255.0) : .white
    }

    /// Luminous accent tone for the cardless "Last used" micro-overline & resume-play glyph:
    /// mirrors CSS `color-mix(in srgb, var(--accent) 62%, white)` on dark surfaces and
    /// `color-mix(in srgb, var(--accent) 88%, black)` on light surfaces.
    public static func lastUsedAccent(forHex hex: String = accentHex, lightBackground: Bool) -> Color {
        let (r8, g8, b8) = rgbChannels(hex) ?? (94, 92, 230)
        let r = Double(r8) / 255.0
        let g = Double(g8) / 255.0
        let b = Double(b8) / 255.0
        if lightBackground {
            return Color(red: r * 0.88, green: g * 0.88, blue: b * 0.88)
        }
        return Color(
            red: r * 0.62 + 0.38,
            green: g * 0.62 + 0.38,
            blue: b * 0.62 + 0.38
        )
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
    public static let ageChip: CGFloat = 4
    public static let poster: CGFloat = 6
    public static let badge: CGFloat = 6
    public static let iconTile: CGFloat = 7
    public static let episodeStill: CGFloat = 10
    public static let chip: CGFloat = 11
    public static let card: CGFloat = 12
    public static let billboard: CGFloat = 12
    public static let hero: CGFloat = 14
    public static let heroCard: CGFloat = 16
    public static let notice: CGFloat = 16
    public static let sheet: CGFloat = 20
    public static let dialog: CGFloat = 28
    public static let pill: CGFloat = 999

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

private let polarOnArtworkGlassTint = Color(
    red: 32.0 / 255.0,
    green: 32.0 / 255.0,
    blue: 36.0 / 255.0,
    opacity: 0.62
)

/// Applies iOS 26 Liquid Glass when available, falling back to `.ultraThinMaterial` + hairline on iOS 17–18,
/// and solid high-contrast surface when iOS Reduce Transparency is enabled.
/// When `onArtwork` is `true`, darkens the glass tint so white `onArtworkInk` remains crisp over bright posters.
public struct PolarGlassBackground<S: InsettableShape>: ViewModifier {
    private let shape: S
    private let interactive: Bool
    private let onArtwork: Bool
    private let tint: Color?
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorScheme) private var colorScheme

    public init(in shape: S, interactive: Bool = false, onArtwork: Bool = false, tint: Color? = nil) {
        self.shape = shape
        self.interactive = interactive
        self.onArtwork = onArtwork
        self.tint = tint
    }

    public func body(content: Content) -> some View {
        let stroke = onArtwork ? PolarColors.onArtworkHairline : PolarColors.glassEdge
        if onArtwork {
            glassContent(content, stroke: stroke)
                .environment(\.colorScheme, .dark)
        } else {
            glassContent(content, stroke: stroke)
        }
    }

    @ViewBuilder
    private func glassContent(_ content: Content, stroke: Color) -> some View {
        if reduceTransparency {
            content
                .background(
                    onArtwork ? PolarColors.onArtworkCanvas.opacity(0.94) : PolarColors.surfaceElevated,
                    in: shape
                )
                .overlay(shape.strokeBorder(stroke, lineWidth: 1))
        } else {
            #if os(iOS)
            if #available(iOS 26.0, *) {
                let resolvedTint = tint ?? (onArtwork ? polarOnArtworkGlassTint : nil)
                if let resolvedTint {
                    if interactive {
                        content.glassEffect(.regular.tint(resolvedTint).interactive(), in: shape)
                    } else {
                        content.glassEffect(.regular.tint(resolvedTint), in: shape)
                    }
                } else {
                    if interactive {
                        content.glassEffect(.regular.interactive(), in: shape)
                    } else {
                        content.glassEffect(.regular, in: shape)
                    }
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
                        if let tint {
                            shape.fill(tint)
                        } else if onArtwork {
                            shape.fill(polarOnArtworkGlassTint)
                        } else if colorScheme == .dark {
                            shape.fill(Color.black.opacity(0.45))
                        }
                    }
            }
            .overlay(shape.strokeBorder(stroke, lineWidth: 0.5))
    }
}

public extension View {
    func polarGlass<S: InsettableShape>(
        in shape: S,
        interactive: Bool = false,
        onArtwork: Bool = false,
        tint: Color? = nil
    ) -> some View {
        modifier(PolarGlassBackground(in: shape, interactive: interactive, onArtwork: onArtwork, tint: tint))
    }

    /// Replaces iOS's default grouped list palette with Polarity's `#0A0A0A` canvas and `#141414` grouped rows
    /// in Dark Mode (`#F4F4F6` / `#FFFFFF` in Light Mode) with `ink 0.08` hairlines and a 44pt minimum row height.
    func polarGroupedList() -> some View {
        #if os(tvOS)
        self
            .background(PolarColors.canvas.ignoresSafeArea())
            .listRowBackground(PolarColors.surface)
            .environment(\.defaultMinListRowHeight, 44)
        #else
        self
            .scrollContentBackground(.hidden)
            .background(PolarColors.canvas.ignoresSafeArea())
            .listRowBackground(PolarColors.surface)
            .listRowSeparatorTint(PolarColors.hairline)
            .environment(\.defaultMinListRowHeight, 44)
        #endif
    }

    /// Explicit grouped list row background (`#141414` dark, `#FFFFFF` light) with Polarity hairline separator.
    func polarGroupedRow() -> some View {
        #if os(tvOS)
        listRowBackground(PolarColors.surface)
        #else
        self
            .listRowBackground(PolarColors.surface)
            .listRowSeparatorTint(PolarColors.hairline)
        #endif
    }
}

/// Primary optical pill CTA button with responsive press spring (respects Reduce Motion).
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
            .scaleEffect(!reduceMotion && configuration.isPressed ? 0.97 : 1.0)
            .opacity(configuration.isPressed ? 0.88 : 1.0)
            .animation(reduceMotion ? nil : .spring(duration: 0.18, bounce: 0), value: configuration.isPressed)
    }
}

/// Accent-filled optical pill CTA button with automatic WCAG-contrast foreground ink.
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
            .scaleEffect(!reduceMotion && configuration.isPressed ? 0.97 : 1.0)
            .opacity(configuration.isPressed ? 0.88 : 1.0)
            .animation(reduceMotion ? nil : .spring(duration: 0.18, bounce: 0), value: configuration.isPressed)
    }
}

/// Compact glass secondary pill / circle button style (respects Reduce Motion & Reduce Transparency).
/// Avoids double-bouncing when iOS 26 interactive Liquid Glass already drives press feedback.
public struct PolarGlassButtonStyle: ButtonStyle {
    private let isCircular: Bool
    private let onArtwork: Bool
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    public init(circular: Bool = false, onArtwork: Bool = false) {
        self.isCircular = circular
        self.onArtwork = onArtwork
    }

    private var usesInteractiveLiquidGlass: Bool {
        #if os(iOS)
        if #available(iOS 26.0, *), !reduceTransparency {
            return true
        }
        #endif
        return false
    }

    public func makeBody(configuration: Configuration) -> some View {
        let fg = onArtwork ? PolarColors.onArtworkInk : PolarColors.ink
        let manualPress = !usesInteractiveLiquidGlass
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
        .scaleEffect(manualPress && !reduceMotion && configuration.isPressed ? 0.96 : 1.0)
        .animation(manualPress && !reduceMotion ? .spring(duration: 0.18, bounce: 0) : nil, value: configuration.isPressed)
    }
}

/// 44pt filter chip button style (`r10` continuous, `ink .16` fill, `ink .13` border + top highlight;
/// selected `ink .24` fill, `ink .60` border).
public struct PolarChipButtonStyle: ButtonStyle {
    private let selected: Bool
    @Environment(\.motionReduced) private var reduceMotion

    public init(selected: Bool = false) {
        self.selected = selected
    }

    public func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        configuration.label
            .polarText(.chip)
            .foregroundStyle(PolarColors.ink)
            .padding(.horizontal, 15)
            .frame(minHeight: 44)
            .background(
                selected ? PolarColors.ink.opacity(0.24) : PolarColors.ink.opacity(0.16),
                in: shape
            )
            .overlay(
                shape.strokeBorder(
                    LinearGradient(
                        colors: [PolarColors.ink.opacity(selected ? 0.22 : 0.16), .clear],
                        startPoint: .top,
                        endPoint: UnitPoint(x: 0.5, y: 0.35)
                    ),
                    lineWidth: 0.75
                )
            )
            .overlay(
                shape.strokeBorder(
                    selected ? PolarColors.ink.opacity(0.60) : PolarColors.ink.opacity(0.13),
                    lineWidth: selected ? 1.2 : 1
                )
            )
            .scaleEffect(!reduceMotion && configuration.isPressed ? 0.96 : 1.0)
            .opacity(configuration.isPressed ? 0.85 : 1.0)
            .animation(reduceMotion ? nil : .spring(duration: 0.18, bounce: 0), value: configuration.isPressed)
    }
}

/// Shared monochrome Polarity chip (`r10` continuous, `minHeight: 44`, `ink .16` fill, `ink .13` border,
/// subtle top highlight; selected `ink .24` fill + `ink .60` border) for Search, Discover, and Library filters.
public struct PolarChip<Label: View>: View {
    public let selected: Bool
    public let action: () -> Void
    @ViewBuilder private let label: () -> Label

    public init(
        selected: Bool = false,
        action: @escaping () -> Void,
        @ViewBuilder label: @escaping () -> Label
    ) {
        self.selected = selected
        self.action = action
        self.label = label
    }

    public var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                label()
            }
            .contentShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .buttonStyle(PolarChipButtonStyle(selected: selected))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Default text + optional icon label for `PolarChip(_:systemImage:selected:action:)`.
public struct PolarChipTitleLabel: View {
    public let title: String
    public let systemImage: String?

    public init(title: String, systemImage: String? = nil) {
        self.title = title
        self.systemImage = systemImage
    }

    public var body: some View {
        HStack(spacing: 6) {
            if let systemImage {
                Image(systemName: systemImage)
                    .font(.polar(14, weight: .semibold, relativeTo: .subheadline))
            }
            Text(title)
                .lineLimit(1)
        }
    }
}

public extension PolarChip where Label == PolarChipTitleLabel {
    init(
        _ title: String,
        systemImage: String? = nil,
        selected: Bool = false,
        action: @escaping () -> Void
    ) {
        self.init(selected: selected, action: action) {
            PolarChipTitleLabel(title: title, systemImage: systemImage)
        }
    }
}

// MARK: - Reusable Polarity Design Components

/// Calm monochrome notice card for Settings, Account, and status explanations
/// (`r16`, fill `.05`, stroke `.06`, `14×18` padding, `14pt` body).
public struct PolarNoticeCard<Trailing: View>: View {
    private let icon: String?
    private let title: String?
    private let message: String
    private let tint: Color?
    @ViewBuilder private let trailing: () -> Trailing

    public init(
        icon: String? = nil,
        title: String? = nil,
        message: String,
        tint: Color? = nil,
        @ViewBuilder trailing: @escaping () -> Trailing
    ) {
        self.icon = icon
        self.title = title
        self.message = message
        self.tint = tint
        self.trailing = trailing
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.notice, style: .continuous)
        HStack(alignment: .top, spacing: 12) {
            if let icon {
                Image(systemName: icon)
                    .font(.polar(18, weight: .medium, relativeTo: .body))
                    .foregroundStyle(tint ?? PolarColors.inkSecondary)
                    .padding(.top, 1)
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: 4) {
                if let title, !title.isEmpty {
                    Text(title)
                        .font(.polar(14, weight: .semibold, relativeTo: .subheadline))
                        .foregroundStyle(PolarColors.ink)
                }
                Text(message)
                    .font(.polar(14, weight: .regular, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineSpacing(3)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            trailing()
        }
        .padding(.vertical, 14)
        .padding(.horizontal, 18)
        .background(PolarColors.ink.opacity(0.05), in: shape)
        .overlay(shape.strokeBorder(PolarColors.ink.opacity(0.06), lineWidth: 1))
    }
}

public extension PolarNoticeCard where Trailing == EmptyView {
    init(
        icon: String? = nil,
        title: String? = nil,
        message: String,
        tint: Color? = nil
    ) {
        self.init(icon: icon, title: title, message: message, tint: tint, trailing: { EmptyView() })
    }
}

/// Monochrome `29×29` (`r7`) settings icon tile (`fill3` surface with `ink` glyph).
public struct PolarMonochromeIconTile: View {
    public let systemName: String
    public let size: CGFloat
    public let cornerRadius: CGFloat
    public let tint: Color?

    public init(
        _ systemName: String,
        size: CGFloat = 29,
        cornerRadius: CGFloat = PolarRadii.iconTile,
        tint: Color? = nil
    ) {
        self.systemName = systemName
        self.size = size
        self.cornerRadius = cornerRadius
        self.tint = tint
    }

    public var body: some View {
        Image(systemName: systemName)
            .font(.polar(size * 0.52, weight: .medium, relativeTo: .subheadline))
            .foregroundStyle(tint ?? PolarColors.ink)
            .frame(width: size, height: size)
            .background(
                PolarColors.fill3,
                in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            )
            .accessibilityHidden(true)
    }
}

/// Shelf / page section header (`20pt Bold`, `-0.008em` tracking) with optional count (`17pt SemiBold` at `ink 0.45`),
/// optional `onSeeAll` making the title itself a 44pt button with inline chevron (`ink 0.50`), and optional trailing slot.
public struct PolarSectionHeader<Trailing: View>: View {
    public let title: String
    public let count: Int?
    public let onSeeAll: (() -> Void)?
    @ViewBuilder private let trailing: () -> Trailing

    public init(
        _ title: String,
        count: Int? = nil,
        onSeeAll: (() -> Void)? = nil,
        @ViewBuilder trailing: @escaping () -> Trailing
    ) {
        self.title = title
        self.count = count
        self.onSeeAll = onSeeAll
        self.trailing = trailing
    }

    public var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: PolarSpacing.xs) {
            if let onSeeAll {
                Button(action: onSeeAll) {
                    titleContent(showChevron: true)
                        .frame(minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PolarFallbackPressStyle(scale: 0.98, dimOpacity: 0.78))
                .accessibilityHint("Shows all \(title)")
            } else {
                titleContent(showChevron: false)
            }

            Spacer(minLength: PolarSpacing.xs)

            trailing()
        }
    }

    private func titleContent(showChevron: Bool) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 7) {
            Text(title)
                .polarText(.section)
                .foregroundStyle(PolarColors.ink)
                .lineLimit(1)

            if let count {
                Text("\(count)")
                    .font(.polar(17, weight: .semibold, relativeTo: .headline).monospacedDigit())
                    .foregroundStyle(PolarColors.ink.opacity(0.45))
            }

            if showChevron {
                Image(systemName: "chevron.right")
                    .font(.polar(14, weight: .bold, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.ink.opacity(0.50))
                    .accessibilityHidden(true)
            }
        }
        .accessibilityAddTraits(.isHeader)
    }
}

public extension PolarSectionHeader where Trailing == EmptyView {
    init(_ title: String, count: Int? = nil, onSeeAll: (() -> Void)? = nil) {
        self.init(title, count: count, onSeeAll: onSeeAll, trailing: { EmptyView() })
    }
}

/// Sentence-case grouped list section header (`13pt Medium`, `inkSecondary`) matching Settings & Account lists.
public struct PolarGroupedSectionHeader: View {
    public let title: String

    public init(_ title: String) {
        self.title = title
    }

    public var body: some View {
        Text(title)
            .font(.polar(13, weight: .medium, relativeTo: .footnote))
            .foregroundStyle(PolarColors.inkSecondary)
            .textCase(nil)
            .accessibilityAddTraits(.isHeader)
    }
}

/// Hero CTA capsule button: prominent white pill (Play/Resume) or dark Liquid Glass capsule (My List / Details),
/// `40pt` capsule height with `44pt` touch target and `...accessibility2` artwork Dynamic Type cap.
public struct PolarHeroGlassButton<Label: View>: View {
    public let prominent: Bool
    public let height: CGFloat
    public let action: () -> Void
    @ViewBuilder private let label: () -> Label
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    public init(
        prominent: Bool,
        height: CGFloat = 40,
        action: @escaping () -> Void,
        @ViewBuilder label: @escaping () -> Label
    ) {
        self.prominent = prominent
        self.height = height
        self.action = action
        self.label = label
    }

    public var body: some View {
        let content = HStack(spacing: 7) { label() }
            .polarText(.heroButton)
            .dynamicTypeSize(...DynamicTypeSize.accessibility2)
            .foregroundStyle(prominent ? PolarColors.onArtworkPillInk : PolarColors.onArtworkInk)
            .frame(maxWidth: .infinity)
            .frame(height: height)
            .contentShape(Capsule())

        if prominent {
            heroButton(content)
        } else {
            // Always dark-pin secondary glass CTAs over hero artwork so Light Mode never washes out to mid-grey.
            heroButton(content)
                .environment(\.colorScheme, .dark)
        }
    }

    @ViewBuilder
    private func heroButton<C: View>(_ content: C) -> some View {
        #if os(iOS)
        if #available(iOS 26.0, *), !reduceTransparency {
            Button(action: action) { content }
                .buttonStyle(.plain)
                .glassEffect(
                    prominent
                        ? .regular.tint(.white).interactive()
                        : .regular.tint(polarOnArtworkGlassTint).interactive(),
                    in: Capsule()
                )
        } else {
            fallbackButton(content)
        }
        #else
        fallbackButton(content)
        #endif
    }

    private func fallbackButton<C: View>(_ content: C) -> some View {
        Button(action: action) {
            content.background {
                if prominent {
                    Capsule().fill(PolarColors.onArtworkPillLight)
                } else if reduceTransparency {
                    Capsule()
                        .fill(Color(red: 28.0 / 255.0, green: 28.0 / 255.0, blue: 32.0 / 255.0, opacity: 0.94))
                        .overlay(Capsule().strokeBorder(Color.white.opacity(0.28), lineWidth: 1))
                } else {
                    Capsule()
                        .fill(.ultraThinMaterial)
                        .overlay(Capsule().fill(polarOnArtworkGlassTint))
                        .overlay(Capsule().strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75))
                }
            }
        }
        .buttonStyle(PolarFallbackPressStyle(scale: 0.97, dimOpacity: 0.88))
    }
}

/// Browse / filter glass chip (`11pt` radius, `44pt` minimum height) using iOS 26 Liquid Glass
/// when available and frosted material fallback on iOS 17–18 / tvOS.
public struct PolarGlassChip<Label: View>: View {
    public let active: Bool
    public let square: Bool
    public let glassID: (String, Namespace.ID)?
    public let action: () -> Void
    @ViewBuilder private let label: () -> Label
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorScheme) private var colorScheme

    public init(
        active: Bool,
        square: Bool = false,
        glassID: (String, Namespace.ID)? = nil,
        action: @escaping () -> Void,
        @ViewBuilder label: @escaping () -> Label
    ) {
        self.active = active
        self.square = square
        self.glassID = glassID
        self.action = action
        self.label = label
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.chip, style: .continuous)
        let content = HStack(spacing: 5) { label() }
            .polarText(.chip)
            .foregroundStyle(PolarColors.ink)
            .fixedSize(horizontal: true, vertical: false)
            .padding(.horizontal, square ? 0 : 15)
            .frame(minWidth: square ? 44 : nil, minHeight: 44)
            .contentShape(shape)

        #if os(iOS)
        if #available(iOS 26.0, *), !reduceTransparency {
            Button(action: action) { content }
                .buttonStyle(.plain)
                .glassEffect(
                    active
                        ? .regular.tint(PolarColors.ink.opacity(0.22)).interactive()
                        : .regular.interactive(),
                    in: shape
                )
                .modifier(PolarGlassIdentityModifier(glassID: glassID))
                .accessibilityAddTraits(active ? .isSelected : [])
        } else {
            fallbackChip(content, shape: shape)
        }
        #else
        fallbackChip(content, shape: shape)
        #endif
    }

    private func fallbackChip<C: View>(_ content: C, shape: RoundedRectangle) -> some View {
        Button(action: action) {
            content.background {
                if reduceTransparency {
                    shape.fill(active ? PolarColors.fill4 : PolarColors.surfaceElevated)
                        .overlay(shape.strokeBorder(PolarColors.ink.opacity(active ? 0.55 : 0.24), lineWidth: 1))
                } else {
                    shape.fill(.ultraThinMaterial)
                        .overlay(shape.fill(colorScheme == .dark ? Color.black.opacity(0.45) : Color.clear))
                        .overlay(shape.fill(PolarColors.ink.opacity(active ? 0.22 : 0.08)))
                        .overlay(shape.strokeBorder(PolarColors.ink.opacity(active ? 0.42 : 0.22), lineWidth: 0.75))
                }
            }
        }
        .buttonStyle(PolarFallbackPressStyle(scale: 0.96, dimOpacity: 0.85))
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

/// Groups sibling `PolarGlassChip` items into a native iOS 26 `GlassEffectContainer` for fluid morphing.
public struct PolarGlassChipGroup<Content: View>: View {
    public let spacing: CGFloat
    @ViewBuilder private let content: () -> Content

    public init(spacing: CGFloat = 8, @ViewBuilder content: @escaping () -> Content) {
        self.spacing = spacing
        self.content = content
    }

    public var body: some View {
        #if os(iOS)
        if #available(iOS 26.0, *) {
            GlassEffectContainer(spacing: spacing) {
                HStack(spacing: spacing) { content() }
            }
        } else {
            HStack(spacing: spacing) { content() }
        }
        #else
        HStack(spacing: spacing) { content() }
        #endif
    }
}

#if os(iOS)
private struct PolarGlassIdentityModifier: ViewModifier {
    let glassID: (String, Namespace.ID)?

    func body(content: Content) -> some View {
        if #available(iOS 26.0, *), let glassID {
            content.glassEffectID(glassID.0, in: glassID.1)
        } else {
            content
        }
    }
}
#endif

private struct PolarFallbackPressStyle: ButtonStyle {
    let scale: CGFloat
    let dimOpacity: Double
    @Environment(\.motionReduced) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(!reduceMotion && configuration.isPressed ? scale : 1.0)
            .opacity(configuration.isPressed ? dimOpacity : 1.0)
            .animation(reduceMotion ? nil : .spring(duration: 0.18, bounce: 0), value: configuration.isPressed)
    }
}

// MARK: - Loading Skeletons

/// Solid neutral loading skeleton block driven by a render-server `CABasicAnimation` on `CALayer.opacity`.
/// Pulses symmetrically on a 1.80s cycle (`0.90s` rise + `0.90s` fall) with a `+35ms` per-block
/// phase stagger locked to a single shared `CACurrentMediaTime()` epoch, consuming zero main-thread CPU
/// at 120Hz. Falls back to a calm static surface when Reduce Motion is active.
public struct PolarSkeleton: View {
    private let cornerRadius: CGFloat
    private let staggerIndex: Int
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme

    public init(cornerRadius: CGFloat = 0, staggerIndex: Int = 0) {
        self.cornerRadius = cornerRadius
        self.staggerIndex = staggerIndex
    }

    public var body: some View {
        let isReduced = reduceMotion
        let isLight = colorScheme == .light

        Group {
            if isReduced {
                let staticColor = isLight
                    ? Color.black.opacity(0.06)
                    : Color.white.opacity((20.0 / 255.0) * 0.65)
                if cornerRadius > 0 {
                    RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                        .fill(staticColor)
                } else {
                    Rectangle()
                        .fill(staticColor)
                }
            } else {
                Color.clear
                    .overlay {
                        PolarSkeletonPulseView(
                            cornerRadius: cornerRadius,
                            staggerIndex: staggerIndex,
                            isLight: isLight
                        )
                    }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

private struct PolarSkeletonPulseView: UIViewRepresentable {
    let cornerRadius: CGFloat
    let staggerIndex: Int
    let isLight: Bool

    func makeUIView(context: Context) -> PolarSkeletonLayerView {
        let view = PolarSkeletonLayerView()
        view.configure(cornerRadius: cornerRadius, staggerIndex: staggerIndex, isLight: isLight)
        return view
    }

    func updateUIView(_ uiView: PolarSkeletonLayerView, context: Context) {
        uiView.configure(cornerRadius: cornerRadius, staggerIndex: staggerIndex, isLight: isLight)
    }
}

@MainActor
private final class PolarSkeletonLayerView: UIView {
    private static let pulseAnimationKey = "polarSkeletonPulse"
    private static let sharedGlobalEpoch: CFTimeInterval = CACurrentMediaTime()
    private static let halfCycleDuration: CFTimeInterval = 0.90
    private static let fullCycleDuration: CFTimeInterval = 1.80
    private static let staggerStep: CFTimeInterval = 0.035
    private static let timingCurve = CAMediaTimingFunction(controlPoints: 0.30, 0.30, 0.50, 0.80)

    /// Dedicated child layer so SwiftUI opacity transitions on the hosting view compose cleanly
    /// without colliding with the infinite CoreAnimation opacity pulse.
    private let pulseLayer = CALayer()
    private var appliedCornerRadius: CGFloat = -1
    private var appliedStaggerIndex: Int = Int.min
    private var appliedIsLight: Bool?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        backgroundColor = .clear
        isOpaque = false
        pulseLayer.cornerCurve = .continuous
        layer.addSublayer(pulseLayer)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if pulseLayer.frame != bounds {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            pulseLayer.frame = bounds
            CATransaction.commit()
        }
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil {
            if let isLight = appliedIsLight, appliedStaggerIndex != Int.min,
               pulseLayer.animation(forKey: Self.pulseAnimationKey) == nil {
                installPulseAnimation(staggerIndex: appliedStaggerIndex, isLight: isLight)
            }
        } else {
            pulseLayer.removeAnimation(forKey: Self.pulseAnimationKey)
        }
    }

    func configure(cornerRadius: CGFloat, staggerIndex: Int, isLight: Bool) {
        let clampedRadius = max(0, cornerRadius)
        let clampedIndex = max(0, staggerIndex)

        if appliedCornerRadius != clampedRadius {
            appliedCornerRadius = clampedRadius
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            pulseLayer.cornerRadius = clampedRadius
            CATransaction.commit()
        }

        let needsAnimationUpdate = appliedStaggerIndex != clampedIndex
            || appliedIsLight != isLight
            || (window != nil && pulseLayer.animation(forKey: Self.pulseAnimationKey) == nil)

        appliedStaggerIndex = clampedIndex
        appliedIsLight = isLight

        if needsAnimationUpdate {
            if window != nil {
                installPulseAnimation(staggerIndex: clampedIndex, isLight: isLight)
            } else {
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                pulseLayer.backgroundColor = (isLight ? UIColor.black : UIColor.white).cgColor
                pulseLayer.opacity = isLight ? 0.025 : 0.0
                CATransaction.commit()
            }
        }
    }

    private func installPulseAnimation(staggerIndex: Int, isLight: Bool) {
        let minOpacity: Float = isLight ? 0.025 : 0.0
        let maxOpacity: Float = isLight ? 0.09 : Float(20.0 / 255.0)

        let now = CACurrentMediaTime()
        var targetGlobalBegin = Self.sharedGlobalEpoch + Double(staggerIndex) * Self.staggerStep
        // Keep high-index blocks immediately active while preserving exact modulo-1.80s phase lock.
        if targetGlobalBegin > now {
            let cyclesAhead = ceil((targetGlobalBegin - now) / Self.fullCycleDuration)
            targetGlobalBegin -= cyclesAhead * Self.fullCycleDuration
        }
        let localBegin = pulseLayer.convertTime(targetGlobalBegin, from: nil)

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        pulseLayer.backgroundColor = (isLight ? UIColor.black : UIColor.white).cgColor
        pulseLayer.opacity = minOpacity
        CATransaction.commit()

        let pulse = CABasicAnimation(keyPath: "opacity")
        pulse.fromValue = minOpacity
        pulse.toValue = maxOpacity
        pulse.duration = Self.halfCycleDuration
        pulse.autoreverses = true
        pulse.repeatCount = .infinity
        pulse.timingFunction = Self.timingCurve
        pulse.fillMode = .both
        pulse.isRemovedOnCompletion = false
        pulse.beginTime = localBegin
        pulseLayer.add(pulse, forKey: Self.pulseAnimationKey)
    }
}

/// Horizontal poster shelf loading skeleton matching `PosterCard` geometry with reading-order stagger.
public struct PolarPosterRowSkeleton: View {
    private let count: Int
    private let showTitle: Bool
    private let showTitles: Bool
    private let staggerOffset: Int
    @Environment(\.polarCardStyle) private var style

    public init(
        count: Int = 5,
        showTitle: Bool = true,
        showTitles: Bool = false,
        staggerOffset: Int = 0
    ) {
        self.count = count
        self.showTitle = showTitle
        self.showTitles = showTitles
        self.staggerOffset = staggerOffset
    }

    public var body: some View {
        let cardBaseStagger = staggerOffset + (showTitle ? 1 : 0)
        VStack(alignment: .leading, spacing: 10) {
            if showTitle {
                PolarSkeleton(cornerRadius: 0, staggerIndex: staggerOffset)
                    .frame(width: 165, height: 22)
                    .padding(.horizontal, PolarSpacing.sm)
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(alignment: .top, spacing: PolarSpacing.xs) {
                    ForEach(0..<count, id: \.self) { index in
                        let cardStagger = cardBaseStagger + index
                        VStack(alignment: .leading, spacing: 6) {
                            PolarSkeleton(cornerRadius: 0, staggerIndex: cardStagger)
                                .frame(width: style.posterWidth, height: style.posterWidth * 1.5)
                            if showTitles {
                                VStack(alignment: .leading, spacing: 2) {
                                    PolarSkeleton(cornerRadius: 0, staggerIndex: cardStagger)
                                        .frame(width: style.posterWidth * 0.78, height: 14)
                                    if style.showDetails {
                                        PolarSkeleton(cornerRadius: 0, staggerIndex: cardStagger)
                                            .frame(width: style.posterWidth * 0.48, height: 12)
                                    }
                                }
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
    private let showTitles: Bool
    private let staggerOffset: Int
    @Environment(\.polarCardStyle) private var style

    public init(
        count: Int = 9,
        minItemWidth: CGFloat = 108,
        showTitles: Bool = false,
        staggerOffset: Int = 0
    ) {
        self.count = count
        self.minItemWidth = minItemWidth
        self.showTitles = showTitles
        self.staggerOffset = staggerOffset
    }

    public var body: some View {
        let columns = [GridItem(.adaptive(minimum: minItemWidth, maximum: 170), spacing: PolarSpacing.sm)]
        LazyVGrid(columns: columns, spacing: PolarSpacing.md) {
            ForEach(0..<count, id: \.self) { index in
                let itemStagger = staggerOffset + index
                VStack(alignment: .leading, spacing: 6) {
                    PolarSkeleton(cornerRadius: 0, staggerIndex: itemStagger)
                        .aspectRatio(2.0 / 3.0, contentMode: .fit)
                    if showTitles {
                        VStack(alignment: .leading, spacing: 2) {
                            PolarSkeleton(cornerRadius: 0, staggerIndex: itemStagger)
                                .frame(height: 14)
                                .padding(.trailing, 20)
                            if style.showDetails {
                                PolarSkeleton(cornerRadius: 0, staggerIndex: itemStagger)
                                    .frame(height: 12)
                                    .padding(.trailing, 52)
                            }
                        }
                    }
                }
            }
        }
        .accessibilityHidden(true)
    }
}

// MARK: - Rating Badge

/// Compact IMDb / score rating badge (always readable over artwork in both Light and Dark Mode).
public struct ImdbRatingBadge: View {
    private let rating: String

    public init(rating: String) {
        self.rating = rating
    }

    @Environment(\.polarCardStyle) private var style

    /// Parses decimal (`"8.4"`) or percentage (`"86%"` → `8.6`) rating strings onto the 0–10 colour scale.
    public static func parsedScore(_ raw: String) -> Double? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        if trimmed.hasSuffix("%") {
            let numberPart = trimmed.dropLast().trimmingCharacters(in: .whitespaces)
            guard let percent = Double(numberPart), percent.isFinite else { return nil }
            return percent / 10.0
        }
        guard let value = Double(trimmed), value.isFinite else { return nil }
        return value > 10.0 ? value / 10.0 : value
    }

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
        let colored = style.ratingColors ? Self.parsedScore(rating).map(Self.scale) : nil
        HStack(spacing: 3) {
            Image(systemName: "star.fill")
                .font(.polar(9, weight: .bold, relativeTo: .caption2))
                .foregroundStyle(colored?.ink ?? PolarColors.imdbGold)
            Text(rating)
                .font(.polar(.caption2, weight: .bold).monospacedDigit())
                .foregroundStyle(colored?.ink ?? PolarColors.onArtworkInk)
        }
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        .padding(.horizontal, 6)
        .padding(.vertical, 3)
        .background(
            colored?.fill ?? PolarColors.onArtworkScrim,
            in: RoundedRectangle(cornerRadius: PolarRadii.badge, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.badge, style: .continuous)
                .strokeBorder(PolarColors.onArtworkHairline, lineWidth: 0.5)
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Rating \(rating)")
    }
}
