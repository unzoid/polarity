import SwiftUI

/// How cards draw (Settings → Appearance → Cards & Layout), set once at the root for every card.
public struct PolarCardStyle: Equatable, Sendable {
    /// Poster width in a row: Compact, Standard, Large.
    public var posterWidth: CGFloat = 114
    public var showTitles = true
    public var showDetails = true
    public var showRatings = true
    /// Rating badges coloured on the episode-ratings scale instead of plain.
    public var ratingColors = false
    /// Settings → Services → Show Title Ratings (off: no ratings anywhere).
    public var ratingsEnabled = true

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
}

public extension PolarSettingsDocument {
    var cardStyle: PolarCardStyle {
        var style = PolarCardStyle()
        switch cardSize {
        case "small": style.posterWidth = 96
        case "large": style.posterWidth = 138
        default: style.posterWidth = 114
        }
        style.showTitles = showCardTitles
        style.showDetails = showCardDetails
        style.showRatings = showCardRatings
        style.ratingColors = ratingColors
        style.ratingsEnabled = ratingsEnabled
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

/// Applies the appearance settings to everything under it: card style, Reduce Motion, and (with Always
/// Reduce) no implicit animations at all.
public struct PolarPreferencesModifier: ViewModifier {
    let settings: PolarSettingsDocument
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion

    public init(settings: PolarSettingsDocument) {
        self.settings = settings
    }

    public func body(content: Content) -> some View {
        let reduced = settings.motionReduced(system: systemReduceMotion)
        content
            .environment(\.polarCardStyle, settings.cardStyle)
            .environment(\.polarSpoilers, settings.spoilerStyle)
            .environment(\.motionReduced, reduced)
            .transaction { if reduced && settings.reduceMotion == "on" { $0.animation = nil } }
    }
}

public extension View {
    func polarPreferences(_ settings: PolarSettingsDocument) -> some View {
        modifier(PolarPreferencesModifier(settings: settings))
    }
}
