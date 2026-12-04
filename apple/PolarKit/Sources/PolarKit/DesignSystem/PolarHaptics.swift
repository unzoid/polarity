import UIKit

/// Lightweight, low-latency haptic feedback helpers for Polarity's tactile controls,
/// pull-to-refresh, bookmarks, scrubbers, and destructive confirmations.
/// Compiles as zero-cost no-ops on tvOS where UIFeedbackGenerator is unavailable.
@MainActor
public enum PolarHaptics {
    #if os(iOS)
    private static let selectionGenerator = UISelectionFeedbackGenerator()
    private static let notificationGenerator = UINotificationFeedbackGenerator()
    private static let lightGenerator = UIImpactFeedbackGenerator(style: .light)
    private static let mediumGenerator = UIImpactFeedbackGenerator(style: .medium)
    private static let softGenerator = UIImpactFeedbackGenerator(style: .soft)
    private static let rigidGenerator = UIImpactFeedbackGenerator(style: .rigid)
    #endif

    public enum ImpactStyle: Sendable {
        case light
        case medium
        case soft
        case rigid
    }

    public static func selection() {
        #if os(iOS)
        selectionGenerator.selectionChanged()
        selectionGenerator.prepare()
        #endif
    }

    public static func impact(_ style: ImpactStyle = .light, intensity: CGFloat = 1.0) {
        #if os(iOS)
        let clamped = min(max(intensity, 0.2), 1.0)
        switch style {
        case .light:
            lightGenerator.impactOccurred(intensity: clamped)
            lightGenerator.prepare()
        case .medium:
            mediumGenerator.impactOccurred(intensity: clamped)
            mediumGenerator.prepare()
        case .soft:
            softGenerator.impactOccurred(intensity: clamped)
            softGenerator.prepare()
        case .rigid:
            rigidGenerator.impactOccurred(intensity: clamped)
            rigidGenerator.prepare()
        }
        #else
        _ = (style, intensity)
        #endif
    }

    public static func success() {
        #if os(iOS)
        notificationGenerator.notificationOccurred(.success)
        notificationGenerator.prepare()
        #endif
    }

    public static func warning() {
        #if os(iOS)
        notificationGenerator.notificationOccurred(.warning)
        notificationGenerator.prepare()
        #endif
    }

    public static func error() {
        #if os(iOS)
        notificationGenerator.notificationOccurred(.error)
        notificationGenerator.prepare()
        #endif
    }
}
