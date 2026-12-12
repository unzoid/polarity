import UIKit

/// Lightweight haptic feedback helpers aligned with Polarity's haptic grammar:
/// - `selection`: tab, season, segment, chip, chapter snap
/// - `impact(.light)`: Play, My List
/// - `impact(.soft)`: hero swipe, subtle notices
/// - `impact(.rigid)`: double-tap seek
/// - `success` / `warning` / `error`: install/sign-in/download complete, destructive confirmation, playback failure
///
/// Maintains persistent `@MainActor` feedback generators pre-warmed on app activation and
/// re-prepared after firing so taps avoid cold per-tap allocations and Taptic Engine wake stalls.
/// Call `prepareSelection()`, `prepareImpact(_:)`, or `prepareNotification()` at gesture start
/// to explicitly prime a generator before continuous interactions. Compiles as zero-cost no-ops on tvOS.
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
    private static var selectionGeneratorStorage: UISelectionFeedbackGenerator?
    private static var notificationGeneratorStorage: UINotificationFeedbackGenerator?
    private static var impactGeneratorsStorage: [ImpactStyle: UIImpactFeedbackGenerator] = [:]
    private static var didInstallLifecycleObserver = false
    private static var lifecycleObserver: (any NSObjectProtocol)?

    private static func uiStyle(for style: ImpactStyle) -> UIImpactFeedbackGenerator.FeedbackStyle {
        switch style {
        case .light: .light
        case .medium: .medium
        case .heavy: .heavy
        case .soft: .soft
        case .rigid: .rigid
        }
    }

    private static func installLifecycleObserverIfNeeded() {
        guard !didInstallLifecycleObserver else { return }
        didInstallLifecycleObserver = true
        lifecycleObserver = NotificationCenter.default.addObserver(
            forName: UIApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { _ in
            MainActor.assumeIsolated {
                PolarHaptics.prewarmOnActive()
            }
        }
    }

    private static func prewarmOnActive() {
        selectionGenerator().prepare()
        impactGenerator(for: .light).prepare()
        impactGenerator(for: .soft).prepare()
        for (style, generator) in impactGeneratorsStorage where style != .light && style != .soft {
            generator.prepare()
        }
        notificationGeneratorStorage?.prepare()
    }

    private static func selectionGenerator() -> UISelectionFeedbackGenerator {
        installLifecycleObserverIfNeeded()
        if let existing = selectionGeneratorStorage {
            return existing
        }
        let generator = UISelectionFeedbackGenerator()
        generator.prepare()
        selectionGeneratorStorage = generator
        return generator
    }

    private static func impactGenerator(for style: ImpactStyle) -> UIImpactFeedbackGenerator {
        installLifecycleObserverIfNeeded()
        if let existing = impactGeneratorsStorage[style] {
            return existing
        }
        let generator = UIImpactFeedbackGenerator(style: uiStyle(for: style))
        generator.prepare()
        impactGeneratorsStorage[style] = generator
        return generator
    }

    private static func notificationGenerator() -> UINotificationFeedbackGenerator {
        installLifecycleObserverIfNeeded()
        if let existing = notificationGeneratorStorage {
            return existing
        }
        let generator = UINotificationFeedbackGenerator()
        generator.prepare()
        notificationGeneratorStorage = generator
        return generator
    }
    #endif

    // MARK: - Gesture Preparation

    /// Primes the cached selection generator ahead of a continuous gesture (e.g., scrubber chapter ticks).
    public static func prepareSelection() {
        #if os(iOS)
        selectionGenerator().prepare()
        #endif
    }

    /// Primes the cached impact generator ahead of a continuous gesture (e.g., hero swipe or drag threshold).
    public static func prepareImpact(_ style: ImpactStyle = .light) {
        #if os(iOS)
        impactGenerator(for: style).prepare()
        #else
        _ = style
        #endif
    }

    /// Primes the cached notification generator ahead of an imminent completion/confirmation gesture.
    public static func prepareNotification() {
        #if os(iOS)
        notificationGenerator().prepare()
        #endif
    }

    /// Signals completion of a continuous gesture. Persistent generators remain cached so
    /// subsequent taps stay allocation-free while iOS automatically idles the Taptic Engine.
    public static func endGesture() {
        // Persistent generators are retained across taps; UIKit automatically returns the
        // Taptic Engine to idle after the short post-prepare window expires.
    }

    // MARK: - Triggers

    public static func selection() {
        #if os(iOS)
        let generator = selectionGenerator()
        generator.selectionChanged()
        generator.prepare()
        #endif
    }

    public static func impact(_ style: ImpactStyle = .light, intensity: CGFloat = 1.0) {
        #if os(iOS)
        let clamped = min(max(intensity, 0.2), 1.0)
        let generator = impactGenerator(for: style)
        generator.impactOccurred(intensity: clamped)
        generator.prepare()
        #else
        _ = (style, intensity)
        #endif
    }

    public static func success() {
        #if os(iOS)
        let generator = notificationGenerator()
        generator.notificationOccurred(.success)
        generator.prepare()
        #endif
    }

    public static func warning() {
        #if os(iOS)
        let generator = notificationGenerator()
        generator.notificationOccurred(.warning)
        generator.prepare()
        #endif
    }

    public static func error() {
        #if os(iOS)
        let generator = notificationGenerator()
        generator.notificationOccurred(.error)
        generator.prepare()
        #endif
    }
}
