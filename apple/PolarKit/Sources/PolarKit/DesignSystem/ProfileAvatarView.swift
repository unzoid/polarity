import PolarFFI
import SwiftUI
import UIKit

public extension Color {
    /// Parses a `#RRGGBB` hex string (used by Rust's `avatarOptions()` palette).
    init(polarHex hex: String) {
        let cleaned = hex.trimmingCharacters(in: CharacterSet(charactersIn: "# "))
        var value: UInt64 = 0
        Scanner(string: cleaned).scanHexInt64(&value)
        let r = Double((value >> 16) & 0xFF) / 255.0
        let g = Double((value >> 8) & 0xFF) / 255.0
        let b = Double(value & 0xFF) / 255.0
        self.init(red: r, green: g, blue: b)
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

    private static let catalog: [String: AvatarOption] = Dictionary(
        uniqueKeysWithValues: avatarOptions().map { ($0.id, $0) }
    )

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
        self.avatarID = avatarID?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        self.name = name
        self.size = size
        self.showBorder = showBorder
        self.cornerRadius = cornerRadius
    }

    private var isGuest: Bool {
        let lower = avatarID.lowercased()
        return lower.isEmpty || lower == "guest"
    }

    private var resolvedID: String {
        Self.resolveAvatarID(avatarID)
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

    /// Returns the bundled transparent character illustration (`notionists` / `thumbs`) for an avatar ID,
    /// or `nil` for `glass` abstract tiles (which render via native SwiftUI radial glows).
    public static func bundledArtwork(for rawID: String) -> UIImage? {
        let id = resolveAvatarID(rawID)
        guard catalog[id]?.style != "glass" else { return nil }
        return UIImage(named: "avatar-\(id)", in: .module, with: nil)
    }

    private var option: AvatarOption? {
        guard !isGuest else { return nil }
        return Self.catalog[resolvedID] ?? Self.catalog["aurora"]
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
        if PolarFont.activeFamily == .polarity {
            let boldName = PolarFont.faceName(for: Font.Weight.bold)
            if UIFont(name: boldName, size: pt) != nil {
                return .custom(boldName, fixedSize: pt)
            }
        }
        return .system(size: pt, weight: .bold)
    }

    private var usesDarkInitials: Bool {
        let fromHex = option?.fromHex ?? "#1d4ed8"
        let toHex = option?.toHex ?? "#22d3ee"
        guard let a = PolarColors.rgbChannels(fromHex),
              let b = PolarColors.rgbChannels(toHex) else {
            return false
        }
        let lumaA = (0.299 * Double(a.0) + 0.587 * Double(a.1) + 0.114 * Double(a.2)) / 255.0
        let lumaB = (0.299 * Double(b.0) + 0.587 * Double(b.1) + 0.114 * Double(b.2)) / 255.0
        return (lumaA + lumaB) * 0.5 > 0.68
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
                let strokeColor: Color = if showBorder && !isGuest {
                    PolarColors.ink.opacity(0.85)
                } else if isGuest {
                    PolarColors.hairlineStrong
                } else {
                    PolarColors.ink.opacity(0.12)
                }
                let strokeWidth: CGFloat = (showBorder && !isGuest) ? borderWidth : (isGuest ? 1.0 : 0.75)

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
        let topColor = isLight
            ? Color(red: 0.875, green: 0.878, blue: 0.902) // #DFE0E6
            : Color(red: 0.188, green: 0.192, blue: 0.216) // #303137
        let bottomColor = isLight
            ? Color(red: 0.808, green: 0.812, blue: 0.843) // #CECFD7
            : Color(red: 0.118, green: 0.122, blue: 0.141) // #1E1F24
        let glyphColor = isLight
            ? Color(red: 0.114, green: 0.114, blue: 0.122).opacity(0.76)
            : Color.white.opacity(0.86)

        return ZStack {
            LinearGradient(
                colors: [topColor, bottomColor],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )

            RadialGradient(
                stops: [
                    .init(color: Color.white.opacity(isLight ? 0.32 : 0.12), location: 0),
                    .init(color: .clear, location: 1),
                ],
                center: UnitPoint(x: 0.28, y: 0.22),
                startRadius: 0,
                endRadius: size * 0.72
            )

            Image(systemName: "person.fill")
                .font(.system(size: max(11, size * 0.48), weight: .semibold))
                .foregroundStyle(glyphColor)
        }
    }

    private var profileTile: some View {
        let fromColor = Color(polarHex: option?.fromHex ?? "#1d4ed8")
        let toColor = Color(polarHex: option?.toHex ?? "#22d3ee")
        let id = resolvedID
        let style = option?.style ?? "glass"

        return ZStack {
            // Mirrors Desktop `.avatar` CSS `linear-gradient(160deg, var(--avatar-from), var(--avatar-to))`.
            LinearGradient(
                colors: [fromColor, toColor],
                startPoint: UnitPoint(x: 0.33, y: 0.03),
                endPoint: UnitPoint(x: 0.67, y: 0.97)
            )

            if style == "glass" {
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
                let darkInk = usesDarkInitials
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
            content
                .clipShape(shape)
                .overlay(shape.strokeBorder(strokeColor, lineWidth: strokeWidth))
        } else {
            content
                .clipShape(Circle())
                .overlay(Circle().strokeBorder(strokeColor, lineWidth: strokeWidth))
        }
    }
}
