import UIKit

/// Lightweight, low-latency haptic feedback helpers for Polarity's tactile controls,
/// pull-to-refresh, bookmarks, scrubbers, and destructive confirmations.
@MainActor
public enum PolarHaptics {
    private static let selectionGenerator = UISelectionFeedbackGenerator()
    private static let notificationGenerator = UINotificationFeedbackGenerator()
    private static let lightGenerator = UIImpactFeedbackGenerator(style: .light)
    private static let mediumGenerator = UIImpactFeedbackGenerator(style: .medium)
    private static let softGenerator = UIImpactFeedbackGenerator(style: .soft)
    private static let rigidGenerator = UIImpactFeedbackGenerator(style: .rigid)

    public enum ImpactStyle: Sendable {
        case light
        case medium
        case soft
        case rigid
    }

    public static func selection() {
        selectionGenerator.selectionChanged()
        selectionGenerator.prepare()
    }

    public static func impact(_ style: ImpactStyle = .light, intensity: CGFloat = 1.0) {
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
    }

    public static func success() {
        notificationGenerator.notificationOccurred(.success)
        notificationGenerator.prepare()
    }

    public static func warning() {
        notificationGenerator.notificationOccurred(.warning)
        notificationGenerator.prepare()
    }

    public static func error() {
        notificationGenerator.notificationOccurred(.error)
        notificationGenerator.prepare()
    }
}
