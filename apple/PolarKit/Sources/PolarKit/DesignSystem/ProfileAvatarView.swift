import PolarFFI
import SwiftUI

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

/// Crisp vector profile avatar styled directly from Rust's `avatarOptions()` palette.
public struct ProfileAvatarView: View {
    public let avatarID: String
    public let name: String
    public var size: CGFloat = 44
    public var showBorder: Bool = false

    @Environment(\.polarAccent) private var accent

    private static let catalog: [String: AvatarOption] = Dictionary(
        uniqueKeysWithValues: avatarOptions().map { ($0.id, $0) }
    )

    public init(avatarID: String, name: String, size: CGFloat = 44, showBorder: Bool = false) {
        self.avatarID = avatarID
        self.name = name
        self.size = size
        self.showBorder = showBorder
    }

    private var option: AvatarOption? {
        Self.catalog[avatarID]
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

    public var body: some View {
        let fromColor = Color(polarHex: option?.fromHex ?? "#1d4ed8")
        let toColor = Color(polarHex: option?.toHex ?? "#22d3ee")

        ZStack {
            LinearGradient(
                colors: [fromColor, toColor],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )

            if option?.style == "glass" {
                Circle()
                    .fill(.white.opacity(0.16))
                    .frame(width: size * 0.72, height: size * 0.72)
                    .offset(x: -size * 0.16, y: -size * 0.18)
                    .blur(radius: size * 0.08)
            }

            Text(initials)
                .font(.polar(size * 0.4, weight: .bold))
                .foregroundStyle(.white)
                .lineLimit(1)
                .minimumScaleFactor(0.5)
                .dynamicTypeSize(...DynamicTypeSize.large)
                .shadow(color: .black.opacity(0.25), radius: 2, y: 1)
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .overlay {
            if showBorder {
                Circle()
                    .strokeBorder(accent, lineWidth: 2.5)
            } else {
                Circle()
                    .strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.75)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(name.isEmpty ? "Profile avatar" : "\(name) profile avatar")
    }
}
