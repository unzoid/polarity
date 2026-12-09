import SwiftUI

/// How cards draw (Settings → Appearance → Cards & Layout), set once at the root for every card.
public struct PolarCardStyle: Equatable, Sendable {
    /// Poster width in a row: Compact (94), Standard (110, Netflix ~3.24 visible), Large (132).
    public var posterWidth: CGFloat = 110
    public var showTitles = true
    public var showDetails = true
    public var showRatings = true
    /// Rating badges coloured on the episode-ratings scale instead of plain.
    public var ratingColors = false
    /// Settings → Services → Show Title Ratings (off: no ratings anywhere).
    public var ratingsEnabled = true
    /// Whether the rating badge sits on the poster corner (`true`) or inline in the caption (`false`).
    public var ratingOnPoster = true

    public init() {}

    /// A badge's rating, honouring both switches.
    public var ratingsShown: Bool { ratingsEnabled && showRatings }
}

/// Settings → Browsing → Spoilers: unwatched episodes keep their still blurred and their story to themselves.
public struct PolarSpoilerStyle: Equatable, Sendable {
    public var blurStills = false
    public var hideOverviews = false
    public init() {}
}

/// Settings → Playback → Mark Watched at: the share of an episode that counts it as watched.
public enum PolarWatched {
    nonisolated(unsafe) public static var threshold: Double = 0.92
}

private struct PolarSpoilerStyleKey: EnvironmentKey {
    static let defaultValue = PolarSpoilerStyle()
}

private struct PolarCardStyleKey: EnvironmentKey {
    static let defaultValue = PolarCardStyle()
}

private struct MotionReducedKey: EnvironmentKey {
    static let defaultValue = false
}

private struct PolarAccentKey: EnvironmentKey {
    static let defaultValue = Color(polarHex: PolarColors.defaultAccentHex)
}

private struct PolarAccentHexKey: EnvironmentKey {
    static let defaultValue = PolarColors.defaultAccentHex
}

private struct PolarFontFamilyKey: EnvironmentKey {
    static let defaultValue: PolarFontFamily = .polarity
}

public extension EnvironmentValues {
    var polarCardStyle: PolarCardStyle {
        get { self[PolarCardStyleKey.self] }
        set { self[PolarCardStyleKey.self] = newValue }
    }

    var polarSpoilers: PolarSpoilerStyle {
        get { self[PolarSpoilerStyleKey.self] }
        set { self[PolarSpoilerStyleKey.self] = newValue }
    }

    /// Reduce Motion as Settings → Appearance decides it: iOS's own switch, or always, or never.
    var motionReduced: Bool {
        get { self[MotionReducedKey.self] }
        set { self[MotionReducedKey.self] = newValue }
    }

    /// Reactive accent color derived from Settings → Appearance → Accent.
    var polarAccent: Color {
        get { self[PolarAccentKey.self] }
        set { self[PolarAccentKey.self] = newValue }
    }

    /// Reactive normalized `#RRGGBB` accent hex string.
    var polarAccentHex: String {
        get { self[PolarAccentHexKey.self] }
        set { self[PolarAccentHexKey.self] = newValue }
    }

    /// Active UI font family preference (`Settings → Appearance → Font`).
    var polarFontFamily: PolarFontFamily {
        get { self[PolarFontFamilyKey.self] }
        set { self[PolarFontFamilyKey.self] = newValue }
    }
}

public extension PolarSettingsDocument {
    var cardStyle: PolarCardStyle {
        var style = PolarCardStyle()
        switch cardSize {
        case "small": style.posterWidth = 94
        case "large": style.posterWidth = 132
        default: style.posterWidth = 110
        }
        style.showTitles = showCardTitles
        style.showDetails = showCardTitles && showCardDetails
        style.showRatings = showCardRatings
        style.ratingColors = ratingColors
        style.ratingsEnabled = ratingsEnabled
        style.ratingOnPoster = cardRatingPosition != "below"
        return style
    }

    var spoilerStyle: PolarSpoilerStyle {
        var style = PolarSpoilerStyle()
        style.blurStills = hideEpisodeThumbs
        style.hideOverviews = hideEpisodeDescriptions
        return style
    }

    /// Whether motion is reduced, given iOS's own setting.
    func motionReduced(system: Bool) -> Bool {
        switch reduceMotion {
        case "on": return true
        case "off": return false
        default: return system
        }
    }
}

/// Applies the appearance settings to everything under it: card style, accent, Reduce Motion, and (with Always
/// Reduce) no implicit animations at all.
public struct PolarPreferencesModifier: ViewModifier {
    let settings: PolarSettingsDocument
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion

    public init(settings: PolarSettingsDocument) {
        self.settings = settings
    }

    public func body(content: Content) -> some View {
        let reduced = settings.motionReduced(system: systemReduceMotion)
        let accentHex = PolarColors.resolveAccent(theme: settings.theme, accentColor: settings.accentColor)
        let accentColor = Color(polarHex: accentHex)
        let fontFamily: PolarFontFamily = settings.uiFont.lowercased() == "system" ? .system : .polarity
        let l10n = PolarL10n.shared
        let resolvedCode = l10n.settingCode == settings.displayLanguage
            ? l10n.activeCode
            : PolarL10n.resolveCode(for: settings.displayLanguage)
        let effectiveLocale = Locale(identifier: resolvedCode)
        let effectiveDirection: LayoutDirection = PolarInterfaceLanguage.rtlCodes.contains(resolvedCode)
            ? .rightToLeft
            : .leftToRight
        content
            .font(.polar(.body, family: fontFamily))
            .environment(\.polarCardStyle, settings.cardStyle)
            .environment(\.polarSpoilers, settings.spoilerStyle)
            .environment(\.motionReduced, reduced)
            .environment(\.polarAccent, accentColor)
            .environment(\.polarAccentHex, accentHex)
            .environment(\.polarFontFamily, fontFamily)
            .environment(\.locale, effectiveLocale)
            .environment(\.layoutDirection, effectiveDirection)
            .environment(\.polarL10n, l10n)
            .onAppear {
                PolarColors.applyAccent(accentHex)
                PolarFont.applyFontPreference(settings.uiFont)
                PolarL10n.shared.apply(settingCode: settings.displayLanguage)
            }
            .onChange(of: accentHex) { _, next in
                PolarColors.applyAccent(next)
            }
            .onChange(of: settings.uiFont) { _, next in
                PolarFont.applyFontPreference(next)
            }
            .onChange(of: settings.displayLanguage) { _, next in
                PolarL10n.shared.apply(settingCode: next)
            }
            .transaction { if reduced && settings.reduceMotion == "on" { $0.animation = nil } }
    }
}

public extension View {
    func polarPreferences(_ settings: PolarSettingsDocument) -> some View {
        modifier(PolarPreferencesModifier(settings: settings))
    }
}
