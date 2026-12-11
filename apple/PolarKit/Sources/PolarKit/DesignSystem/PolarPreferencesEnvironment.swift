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

private struct PolarWatchedThresholdKey: EnvironmentKey {
    static let defaultValue: Double = 0.92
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

    /// Reactive watched-completion fraction (`Settings → Playback → Mark Watched at`, default `0.92`).
    var polarWatchedThreshold: Double {
        get { self[PolarWatchedThresholdKey.self] }
        set { self[PolarWatchedThresholdKey.self] = newValue }
    }
}

/// Narrow visual, typography, localization, and motion preference snapshot consumed at the root
/// view tree so mutating frequently-updated playback, subtitle, or source settings never invalidates
/// root views or ripples environment updates across mounted tabs.
public struct PolarAppearancePreferences: Equatable, Sendable {
    public var colorScheme: String = "dark"
    public var theme: String = "polar"
    public var accentColor: String = PolarColors.defaultAccentHex
    public var uiFont: String = "polarity"
    public var displayLanguage: String = ""
    public var reduceMotion: String = "system"
    public var cardStyle: PolarCardStyle = PolarCardStyle()
    public var spoilerStyle: PolarSpoilerStyle = PolarSpoilerStyle()
    public var watchedThreshold: Double = 0.92

    public init() {}

    public init(from settings: PolarSettingsDocument) {
        self.colorScheme = settings.colorScheme
        self.theme = settings.theme
        self.accentColor = settings.accentColor
        self.uiFont = settings.uiFont
        self.displayLanguage = settings.displayLanguage
        self.reduceMotion = settings.reduceMotion
        var style = settings.cardStyle
        if !style.showTitles {
            style.showDetails = false
        }
        self.cardStyle = style
        self.spoilerStyle = settings.spoilerStyle
        self.watchedThreshold = Double(settings.watchedThreshold) / 100.0
    }

    public var resolvedColorScheme: ColorScheme? {
        switch colorScheme {
        case "light": .light
        case "system": nil
        default: .dark
        }
    }

    public var resolvedAccentHex: String {
        PolarColors.resolveAccent(theme: theme, accentColor: accentColor)
    }

    public var resolvedAccentColor: Color {
        Color(polarHex: resolvedAccentHex)
    }

    public var resolvedFontFamily: PolarFontFamily {
        uiFont.lowercased() == "system" ? .system : .polarity
    }

    /// Whether motion is reduced, given the system accessibility switch.
    public func motionReduced(system: Bool) -> Bool {
        switch reduceMotion {
        case "on": return true
        case "off": return false
        default: return system
        }
    }
}

public extension PolarSettingsDocument {
    var appearancePreferences: PolarAppearancePreferences {
        PolarAppearancePreferences(from: self)
    }

    var cardStyle: PolarCardStyle {
        var style = PolarCardStyle()
        switch cardSize {
        case "small": style.posterWidth = 94
        case "large": style.posterWidth = 132
        default: style.posterWidth = 110
        }
        style.showTitles = showCardTitles
        style.showDetails = showCardTitles && showCardDetails
        style.showRatings = ratingsEnabled && showCardRatings && ratingsImdb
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
    let preferences: PolarAppearancePreferences
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion

    public init(preferences: PolarAppearancePreferences) {
        self.preferences = preferences
    }

    public init(settings: PolarSettingsDocument) {
        self.preferences = PolarAppearancePreferences(from: settings)
    }

    public func body(content: Content) -> some View {
        let reduced = preferences.motionReduced(system: systemReduceMotion)
        let accentHex = preferences.resolvedAccentHex
        let accentColor = Color(polarHex: accentHex)
        let fontFamily = preferences.resolvedFontFamily
        let l10n = PolarL10n.shared
        let resolvedCode = l10n.settingCode == preferences.displayLanguage
            ? l10n.activeCode
            : PolarL10n.resolveCode(for: preferences.displayLanguage)
        let effectiveLocale = Locale(identifier: resolvedCode)
        let effectiveDirection: LayoutDirection = PolarInterfaceLanguage.rtlCodes.contains(resolvedCode)
            ? .rightToLeft
            : .leftToRight
        content
            .font(.polar(.body, family: fontFamily))
            .environment(\.polarCardStyle, preferences.cardStyle)
            .environment(\.polarSpoilers, preferences.spoilerStyle)
            .environment(\.motionReduced, reduced)
            .environment(\.polarAccent, accentColor)
            .environment(\.polarAccentHex, accentHex)
            .environment(\.polarFontFamily, fontFamily)
            .environment(\.polarWatchedThreshold, preferences.watchedThreshold)
            .environment(\.locale, effectiveLocale)
            .environment(\.layoutDirection, effectiveDirection)
            .environment(\.polarL10n, l10n)
            .onAppear {
                PolarColors.applyAccent(accentHex)
                PolarFont.applyFontPreference(preferences.uiFont)
                PolarWatched.threshold = preferences.watchedThreshold
                PolarL10n.shared.apply(settingCode: preferences.displayLanguage)
            }
            .onChange(of: accentHex) { _, next in
                PolarColors.applyAccent(next)
            }
            .onChange(of: preferences.uiFont) { _, next in
                PolarFont.applyFontPreference(next)
            }
            .onChange(of: preferences.watchedThreshold) { _, next in
                PolarWatched.threshold = next
            }
            .onChange(of: preferences.displayLanguage) { _, next in
                PolarL10n.shared.apply(settingCode: next)
            }
            .transaction { if reduced && preferences.reduceMotion == "on" { $0.animation = nil } }
    }
}

public extension View {
    func polarPreferences(_ settings: PolarSettingsDocument) -> some View {
        modifier(PolarPreferencesModifier(settings: settings))
    }

    func polarPreferences(_ preferences: PolarAppearancePreferences) -> some View {
        modifier(PolarPreferencesModifier(preferences: preferences))
    }
}
