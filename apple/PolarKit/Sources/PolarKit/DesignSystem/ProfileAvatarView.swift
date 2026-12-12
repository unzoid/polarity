import PolarFFI
import SwiftUI
import UIKit

public extension Color {
    /// Parses `#RGB`, `#RRGGBB`, or `#RRGGBBAA` hex strings (with or without leading `#`)
    /// using a zero-allocation UTF-8 bit-shift parser.
    init(polarHex hex: String) {
        let utf8 = hex.utf8
        var start = utf8.startIndex
        var end = utf8.endIndex

        @inline(__always)
        func isTrimmed(_ byte: UInt8) -> Bool {
            byte == 0x23 /* '#' */ || byte == 0x20 /* ' ' */ || byte == 0x09 /* '\t' */ || byte == 0x0A /* '\n' */ || byte == 0x0D /* '\r' */
        }

        while start < end, isTrimmed(utf8[start]) {
            utf8.formIndex(after: &start)
        }
        while end > start {
            let prev = utf8.index(before: end)
            if isTrimmed(utf8[prev]) {
                end = prev
            } else {
                break
            }
        }

        var value: UInt64 = 0
        var digits = 0
        var index = start
        while index < end {
            let byte = utf8[index]
            let nibble: UInt64
            if byte >= 0x30 && byte <= 0x39 {        // '0'...'9'
                nibble = UInt64(byte - 0x30)
            } else if byte >= 0x41 && byte <= 0x46 { // 'A'...'F'
                nibble = UInt64(byte - 0x41 + 10)
            } else if byte >= 0x61 && byte <= 0x66 { // 'a'...'f'
                nibble = UInt64(byte - 0x61 + 10)
            } else {
                break
            }
            if digits < 16 {
                value = (value << 4) | nibble
            }
            digits += 1
            utf8.formIndex(after: &index)
        }

        switch digits {
        case 3:
            let r = Double(((value >> 8) & 0xF) * 17) / 255.0
            let g = Double(((value >> 4) & 0xF) * 17) / 255.0
            let b = Double((value & 0xF) * 17) / 255.0
            self.init(red: r, green: g, blue: b)
        case 8:
            let r = Double((value >> 24) & 0xFF) / 255.0
            let g = Double((value >> 16) & 0xFF) / 255.0
            let b = Double((value >> 8) & 0xFF) / 255.0
            let a = Double(value & 0xFF) / 255.0
            self.init(red: r, green: g, blue: b, opacity: a)
        default:
            let r = Double((value >> 16) & 0xFF) / 255.0
            let g = Double((value >> 8) & 0xFF) / 255.0
            let b = Double(value & 0xFF) / 255.0
            self.init(red: r, green: g, blue: b)
        }
    }
}

/// Crisp profile avatar matching Desktop Polarity's `Avatar.tsx` (`glass` abstract tiles +
/// DiceBear `notionists` / `thumbs` character artwork from `Avatars.xcassets`), shared across
/// iOS, iPadOS, and Apple TV (`apple-tv/Sources/SignInView.swift`).
///
/// Pass `cornerRadius: nil` (default) for a circular avatar, or a continuous corner radius
/// (e.g. `cornerRadius: 6` at `28pt`) for Polarity's desktop/header rounded-square avatar tile.
/// Signed-out guest headers (`cornerRadius != nil` with an empty or `"guest"` avatar ID)
/// render as a bare monochrome `person.crop.circle` icon with no tile or border.
public struct ProfileAvatarView: View {
    public let avatarID: String
    public let name: String
    public var size: CGFloat = 44
    public var showBorder: Bool = false
    public var cornerRadius: CGFloat? = nil

    @Environment(\.colorScheme) private var colorScheme

    private let isGuestAvatar: Bool
    private let resolvedAvatarID: String

    private struct ResolvedAvatarStyle: Sendable {
        let fromColor: Color
        let toColor: Color
        let isGlass: Bool
        let usesDarkInitials: Bool
    }

    private static let boldInitialsFaceName = PolarFont.faceName(for: Font.Weight.bold)

    private static let catalog: [String: AvatarOption] = Dictionary(
        uniqueKeysWithValues: avatarOptions().map { ($0.id, $0) }
    )

    private static let defaultStyle = makeResolvedStyle(
        fromHex: "#1d4ed8",
        toHex: "#22d3ee",
        style: "glass"
    )

    private static let resolvedStyles: [String: ResolvedAvatarStyle] = Dictionary(
        uniqueKeysWithValues: catalog.map { id, option in
            (
                id,
                makeResolvedStyle(
                    fromHex: option.fromHex,
                    toHex: option.toHex,
                    style: option.style
                )
            )
        }
    )

    private static func makeResolvedStyle(fromHex: String, toHex: String, style: String) -> ResolvedAvatarStyle {
        let usesDarkInitials: Bool
        if let a = PolarColors.rgbChannels(fromHex),
           let b = PolarColors.rgbChannels(toHex) {
            let lumaA = (0.299 * Double(a.0) + 0.587 * Double(a.1) + 0.114 * Double(a.2)) / 255.0
            let lumaB = (0.299 * Double(b.0) + 0.587 * Double(b.1) + 0.114 * Double(b.2)) / 255.0
            usesDarkInitials = (lumaA + lumaB) * 0.5 > 0.68
        } else {
            usesDarkInitials = false
        }
        return ResolvedAvatarStyle(
            fromColor: Color(polarHex: fromHex),
            toColor: Color(polarHex: toHex),
            isGlass: style == "glass",
            usesDarkInitials: usesDarkInitials
        )
    }

    /// Legacy avatar ID aliases matching `LEGACY` in `src/lib/account/avatars.ts` and `crates/account/src/avatars.rs`.
    private static let legacyAliases: [String: String] = [
        "blue": "aurora",
        "amber": "ember",
        "green": "lagoon",
        "red": "coral",
        "violet": "dusk",
        "teal": "tide",
        "pink": "noor",
        "slate": "graphite",
        "orange": "otto",
        "lime": "moss",
        "cat": "pip",
        "bear": "bo",
        "robot": "rex",
        "alien": "momo",
        "ghost": "iris",
        "monster": "fig",
        "fox": "kai",
        "frog": "zuzu",
        "panda": "milo",
        "owl": "ada",
    ]

    /// Dual-radial glass highlight anchors mirroring `GLASS_AVATARS` in `src/components/glassAvatars.ts`.
    private static let glassHighlights: [String: (UnitPoint, CGFloat, UnitPoint, CGFloat)] = [
        "aurora": (UnitPoint(x: 0.28, y: 0.72), 0.62, UnitPoint(x: 0.82, y: 0.24), 0.54),
        "ember": (UnitPoint(x: 0.24, y: 0.30), 0.60, UnitPoint(x: 0.74, y: 0.18), 0.56),
        "lagoon": (UnitPoint(x: 0.22, y: 0.24), 0.58, UnitPoint(x: 0.66, y: 0.74), 0.56),
        "dusk": (UnitPoint(x: 0.30, y: 0.44), 0.62, UnitPoint(x: 0.78, y: 0.22), 0.54),
        "moss": (UnitPoint(x: 0.64, y: 0.24), 0.58, UnitPoint(x: 0.36, y: 0.70), 0.60),
        "tide": (UnitPoint(x: 0.48, y: 0.82), 0.60, UnitPoint(x: 0.78, y: 0.42), 0.54),
        "coral": (UnitPoint(x: 0.72, y: 0.26), 0.58, UnitPoint(x: 0.20, y: 0.68), 0.58),
        "graphite": (UnitPoint(x: 0.68, y: 0.52), 0.60, UnitPoint(x: 0.26, y: 0.26), 0.54),
    ]

    public init(
        avatarID: String?,
        name: String,
        size: CGFloat = 44,
        showBorder: Bool = false,
        cornerRadius: CGFloat? = nil
    ) {
        let trimmed = avatarID?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        self.avatarID = trimmed
        let lower = trimmed.lowercased()
        let guest = lower.isEmpty || lower == "guest"
        self.isGuestAvatar = guest
        if guest {
            self.resolvedAvatarID = "aurora"
        } else {
            let canonical = Self.legacyAliases[lower] ?? lower
            self.resolvedAvatarID = Self.catalog[canonical] != nil ? canonical : "aurora"
        }
        self.name = name
        self.size = size
        self.showBorder = showBorder
        self.cornerRadius = cornerRadius
    }

    private var isGuest: Bool {
        isGuestAvatar
    }

    /// Normalizes a profile avatar ID (including legacy aliases like `"panda"` → `"milo"`),
    /// matching `avatarDef()` in Desktop's `src/lib/account/avatars.ts`.
    public static func resolveAvatarID(_ rawID: String) -> String {
        let lower = rawID.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let canonical = legacyAliases[lower] ?? lower
        if catalog[canonical] != nil {
            return canonical
        }
        return "aurora"
    }

    /// Returns the primary gradient palette `(from, to)` for a profile avatar ID.
    public static func palette(for avatarID: String) -> (from: Color, to: Color) {
        let resolved = resolveAvatarID(avatarID)
        let style = resolvedStyles[resolved] ?? defaultStyle
        return (style.fromColor, style.toColor)
    }

    /// Returns the bundled transparent character illustration (`notionists` / `thumbs`) for an avatar ID,
    /// or `nil` for `glass` abstract tiles (which render via native SwiftUI radial glows).
    public static func bundledArtwork(for rawID: String) -> UIImage? {
        let id = resolveAvatarID(rawID)
        guard catalog[id]?.style != "glass" else { return nil }
        return UIImage(named: "avatar-\(id)", in: .module, with: nil)
    }

    private var initials: String {
        let parts = name
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .split(whereSeparator: \.isWhitespace)
        if parts.isEmpty { return "P" }
        if parts.count == 1 {
            return String(parts[0].prefix(1)).uppercased()
        }
        return (String(parts[0].prefix(1)) + String(parts[1].prefix(1))).uppercased()
    }

    private var initialsFont: Font {
        let pt = max(10, size * 0.40)
        if PolarFont.activeFamily == .polarity, PolarFont.isFaceAvailable(Self.boldInitialsFaceName) {
            return .custom(Self.boldInitialsFaceName, fixedSize: pt)
        }
        return .system(size: pt, weight: .bold)
    }

    public var body: some View {
        Group {
            if cornerRadius != nil, isGuest, size <= 36 {
                let iconSize = max(16, (size * 0.78).rounded())
                Image(systemName: "person.crop.circle")
                    .font(.system(size: iconSize, weight: .regular))
                    .symbolRenderingMode(.monochrome)
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: size, height: size)
            } else {
                let borderWidth: CGFloat = size <= 32 ? 1.25 : 2.0
                let strokeColor: Color = if showBorder {
                    PolarColors.ink.opacity(0.85)
                } else if isGuest {
                    .clear
                } else {
                    PolarColors.ink.opacity(0.12)
                }
                let strokeWidth: CGFloat = showBorder ? borderWidth : (isGuest ? 0 : 0.75)

                avatarContent
                    .frame(width: size, height: size)
                    .modifier(AvatarClipAndStrokeModifier(
                        cornerRadius: cornerRadius,
                        strokeColor: strokeColor,
                        strokeWidth: strokeWidth
                    ))
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            L10n.AppleSettings.avatarAccessibility(
                name: name.isEmpty ? L10n.AppleSettings.profileFallbackName : name
            )
        )
    }

    @ViewBuilder
    private var avatarContent: some View {
        if isGuest {
            guestTile
        } else {
            profileTile
        }
    }

    private var guestTile: some View {
        let isLight = colorScheme == .light
        let fillColor = isLight
            ? Color(white: 0.90)
            : Color(white: 0.14)
        let glyphColor = isLight
            ? Color(red: 0.114, green: 0.114, blue: 0.122).opacity(0.76)
            : Color.white.opacity(0.86)

        return ZStack {
            fillColor

            Image(systemName: "person.fill")
                .font(.system(size: max(11, size * 0.48), weight: .semibold))
                .foregroundStyle(glyphColor)
        }
    }

    private var profileTile: some View {
        let id = resolvedAvatarID
        let resolvedStyle = Self.resolvedStyles[id] ?? Self.resolvedStyles["aurora"] ?? Self.defaultStyle

        return ZStack {
            // Mirrors Desktop `.avatar` CSS `linear-gradient(160deg, var(--avatar-from), var(--avatar-to))`.
            LinearGradient(
                colors: [resolvedStyle.fromColor, resolvedStyle.toColor],
                startPoint: UnitPoint(x: 0.33, y: 0.03),
                endPoint: UnitPoint(x: 0.67, y: 0.97)
            )

            if resolvedStyle.isGlass {
                let spec = Self.glassHighlights[id] ?? (UnitPoint(x: 0.28, y: 0.26), 0.60, UnitPoint(x: 0.78, y: 0.72), 0.54)
                RadialGradient(
                    stops: [
                        .init(color: Color.white.opacity(0.55), location: 0),
                        .init(color: Color.white.opacity(0.18), location: 0.65),
                        .init(color: .clear, location: 1),
                    ],
                    center: spec.0,
                    startRadius: 0,
                    endRadius: size * spec.1
                )
                RadialGradient(
                    stops: [
                        .init(color: Color.white.opacity(0.42), location: 0),
                        .init(color: Color.white.opacity(0.12), location: 0.60),
                        .init(color: .clear, location: 1),
                    ],
                    center: spec.2,
                    startRadius: 0,
                    endRadius: size * spec.3
                )
            } else if let artImage = Self.bundledArtwork(for: id) {
                Image(uiImage: artImage)
                    .resizable()
                    .interpolation(.high)
                    .antialiased(true)
                    .scaledToFill()
            } else {
                let darkInk = resolvedStyle.usesDarkInitials
                Text(initials)
                    .font(initialsFont)
                    .foregroundStyle(darkInk ? Color(red: 0.08, green: 0.08, blue: 0.10) : Color.white)
                    .lineLimit(1)
                    .minimumScaleFactor(0.5)
                    .shadow(
                        color: darkInk ? Color.white.opacity(0.25) : Color.black.opacity(0.28),
                        radius: 2,
                        y: 1
                    )
            }
        }
    }
}

private struct AvatarClipAndStrokeModifier: ViewModifier {
    let cornerRadius: CGFloat?
    let strokeColor: Color
    let strokeWidth: CGFloat

    func body(content: Content) -> some View {
        if let cornerRadius {
            let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            if strokeWidth > 0 {
                content
                    .clipShape(shape)
                    .overlay(shape.strokeBorder(strokeColor, lineWidth: strokeWidth))
            } else {
                content
                    .clipShape(shape)
            }
        } else {
            if strokeWidth > 0 {
                content
                    .clipShape(Circle())
                    .overlay(Circle().strokeBorder(strokeColor, lineWidth: strokeWidth))
            } else {
                content
                    .clipShape(Circle())
            }
        }
    }
}
