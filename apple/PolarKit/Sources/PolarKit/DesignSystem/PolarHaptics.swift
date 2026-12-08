import UIKit

/// Lightweight haptic feedback helpers aligned with Polarity's haptic grammar:
/// - `selection`: tab, season, segment, chip, chapter snap
/// - `impact(.light)`: Play, My List
/// - `impact(.soft)`: hero swipe, subtle notices
/// - `impact(.rigid)`: double-tap seek
/// - `success` / `warning` / `error`: install/sign-in/download complete, destructive confirmation, playback failure
///
/// One-shot calls fire without leaving the Taptic Engine spun up afterward. Call `prepareSelection()`,
/// `prepareImpact(_:)`, or `prepareNotification()` at gesture start and `endGesture()` on gesture end
/// for zero-latency continuous interactions. Compiles as zero-cost no-ops on tvOS.
@MainActor
public enum PolarHaptics {
    public enum ImpactStyle: Hashable, Sendable {
        case light
        case medium
        case heavy
        case soft
        case rigid
    }

    #if os(iOS)
    private static var preparedSelection: UISelectionFeedbackGenerator?
    private static var preparedNotification: UINotificationFeedbackGenerator?
    private static var preparedImpacts: [ImpactStyle: UIImpactFeedbackGenerator] = [:]

    private static func uiStyle(for style: ImpactStyle) -> UIImpactFeedbackGenerator.FeedbackStyle {
        switch style {
        case .light: .light
        case .medium: .medium
        case .heavy: .heavy
        case .soft: .soft
        case .rigid: .rigid
        }
    }
    #endif

    // MARK: - Gesture Preparation

    /// Primes a selection generator ahead of a continuous gesture (e.g., scrubber chapter ticks).
    /// Pair with `endGesture()` when the gesture completes.
    public static func prepareSelection() {
        #if os(iOS)
        let generator = preparedSelection ?? UISelectionFeedbackGenerator()
        generator.prepare()
        preparedSelection = generator
        #endif
    }

    /// Primes an impact generator ahead of a continuous gesture (e.g., hero swipe or drag threshold).
    /// Pair with `endGesture()` when the gesture completes.
    public static func prepareImpact(_ style: ImpactStyle = .light) {
        #if os(iOS)
        let generator = preparedImpacts[style] ?? UIImpactFeedbackGenerator(style: uiStyle(for: style))
        generator.prepare()
        preparedImpacts[style] = generator
        #else
        _ = style
        #endif
    }

    /// Primes a notification generator ahead of an imminent completion/confirmation gesture.
    public static func prepareNotification() {
        #if os(iOS)
        let generator = preparedNotification ?? UINotificationFeedbackGenerator()
        generator.prepare()
        preparedNotification = generator
        #endif
    }

    /// Releases any gesture-prepared generators so the Taptic Engine returns to idle immediately.
    public static func endGesture() {
        #if os(iOS)
        preparedSelection = nil
        preparedNotification = nil
        preparedImpacts.removeAll()
        #endif
    }

    // MARK: - Triggers

    public static func selection() {
        #if os(iOS)
        if let prepared = preparedSelection {
            prepared.selectionChanged()
            prepared.prepare()
        } else {
            let generator = UISelectionFeedbackGenerator()
            generator.selectionChanged()
        }
        #endif
    }

    public static func impact(_ style: ImpactStyle = .light, intensity: CGFloat = 1.0) {
        #if os(iOS)
        let clamped = min(max(intensity, 0.2), 1.0)
        if let prepared = preparedImpacts[style] {
            prepared.impactOccurred(intensity: clamped)
            prepared.prepare()
        } else {
            let generator = UIImpactFeedbackGenerator(style: uiStyle(for: style))
            generator.impactOccurred(intensity: clamped)
        }
        #else
        _ = (style, intensity)
        #endif
    }

    public static func success() {
        #if os(iOS)
        if let prepared = preparedNotification {
            prepared.notificationOccurred(.success)
        } else {
            UINotificationFeedbackGenerator().notificationOccurred(.success)
        }
        #endif
    }

    public static func warning() {
        #if os(iOS)
        if let prepared = preparedNotification {
            prepared.notificationOccurred(.warning)
        } else {
            UINotificationFeedbackGenerator().notificationOccurred(.warning)
        }
        #endif
    }

    public static func error() {
        #if os(iOS)
        if let prepared = preparedNotification {
            prepared.notificationOccurred(.error)
        } else {
            UINotificationFeedbackGenerator().notificationOccurred(.error)
        }
        #endif
    }
}
