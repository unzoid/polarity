import AVFoundation
import AVKit
import MediaPlayer
import SwiftUI
import UIKit

/// Container view that keeps its hosted video surface (`PolarMpvSurfaceView` or `AVFallbackSurfaceView`)
/// sized synchronously to `bounds` across rotations and PiP / AirPlay surface handoffs.
private final class PolarSurfaceContainerView: UIView {
    override func layoutSubviews() {
        super.layoutSubviews()
        for child in subviews where child.frame != bounds {
            child.frame = bounds
        }
    }
}

/// Embeds `PolarPlayerController.videoSurfaceView` (`PolarMpvSurfaceView` or `AVFallbackSurfaceView`)
/// directly inside a SwiftUI `ZStack` with zero transparent-WebView layering workarounds.
public struct PolarVideoSurface: UIViewRepresentable {
    public let surfaceView: UIView

    public init(surfaceView: UIView) {
        self.surfaceView = surfaceView
    }

    public func makeUIView(context: Context) -> UIView {
        let container = PolarSurfaceContainerView(frame: .zero)
        container.backgroundColor = .black
        attach(surfaceView, to: container)
        return container
    }

    public func updateUIView(_ uiView: UIView, context: Context) {
        if surfaceView.superview !== uiView {
            uiView.subviews.forEach { $0.removeFromSuperview() }
            attach(surfaceView, to: uiView)
        } else if surfaceView.frame != uiView.bounds {
            surfaceView.frame = uiView.bounds
        }
    }

    private func attach(_ child: UIView, to container: UIView) {
        child.removeFromSuperview()
        child.frame = container.bounds
        child.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        container.addSubview(child)
    }
}

/// Native AirPlay route picker button (`AVRoutePickerView`), reactive to `@Environment(\.polarAccent)`.
public struct AirPlayRoutePicker: UIViewRepresentable {
    public var activeColor: Color?
    @Environment(\.polarAccent) private var polarAccent

    public init(activeColor: Color? = nil) {
        self.activeColor = activeColor
    }

    public func makeUIView(context: Context) -> AVRoutePickerView {
        let picker = AVRoutePickerView(frame: .zero)
        picker.tintColor = .white
        picker.activeTintColor = UIColor(activeColor ?? polarAccent)
        picker.prioritizesVideoDevices = true
        picker.accessibilityLabel = "AirPlay"
        return picker
    }

    public func updateUIView(_ uiView: AVRoutePickerView, context: Context) {
        uiView.activeTintColor = UIColor(activeColor ?? polarAccent)
    }
}

/// Native iOS scene-based orientation, screen brightness, and hardware volume utilities for full-screen video playback.
@MainActor
public enum PlayerSceneUtilities {
    #if os(iOS)
    private static var hiddenVolumeView: MPVolumeView?
    private static var volumeControlAttachCount: Int = 0
    #endif

    public static var activeWindowScene: UIWindowScene? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive }
            ?? UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
    }

    #if os(iOS)
    private static var keyWindow: UIWindow? {
        activeWindowScene?.windows.first(where: \.isKeyWindow)
            ?? activeWindowScene?.windows.first
    }
    #endif

    public static var isPhone: Bool {
        UIDevice.current.userInterfaceIdiom == .phone
    }

    public static var isLandscape: Bool {
        #if os(iOS)
        activeWindowScene?.interfaceOrientation.isLandscape ?? false
        #else
        true
        #endif
    }

    /// Requests a native window scene rotation between landscape and portrait (works even when Control Center lock is on).
    public static func requestOrientation(landscape: Bool) {
        #if os(iOS)
        guard let scene = activeWindowScene else { return }
        let mask: UIInterfaceOrientationMask = landscape ? .landscape : .portrait
        let prefs = UIWindowScene.GeometryPreferences.iOS(interfaceOrientations: mask)
        scene.requestGeometryUpdate(prefs, errorHandler: nil)
        #else
        _ = landscape
        #endif
    }

    public static var screenBrightness: Double {
        #if os(iOS)
        Double((activeWindowScene?.screen ?? UIScreen.main).brightness)
        #else
        1.0
        #endif
    }

    public static func setScreenBrightness(_ value: Double) {
        #if os(iOS)
        let clamped = CGFloat(min(max(value, 0.0), 1.0))
        (activeWindowScene?.screen ?? UIScreen.main).brightness = clamped
        #else
        _ = value
        #endif
    }

    /// Current iOS hardware output volume (`0.0...1.0`) from `AVAudioSession`.
    public static var systemVolume: Double {
        #if os(iOS)
        Double(min(max(AVAudioSession.sharedInstance().outputVolume, 0.0), 1.0))
        #else
        1.0
        #endif
    }

    /// Attaches an in-bounds `1×1` (`alpha = 0.01`) `MPVolumeView` strictly scoped to `PlayerView`'s lifecycle
    /// so volume swipes adjust hardware output cleanly without leaking global HUD suppression across the app.
    public static func attachVolumeControl() {
        #if os(iOS)
        volumeControlAttachCount += 1
        _ = ensureVolumeViewAttached()
        #endif
    }

    /// Detaches and releases the player-scoped `MPVolumeView` when `PlayerView` exits or backgrounds.
    public static func detachVolumeControl() {
        #if os(iOS)
        volumeControlAttachCount = max(0, volumeControlAttachCount - 1)
        if volumeControlAttachCount == 0 {
            hiddenVolumeView?.removeFromSuperview()
            hiddenVolumeView = nil
        }
        #endif
    }

    #if os(iOS)
    @discardableResult
    private static func ensureVolumeViewAttached() -> MPVolumeView? {
        guard let window = keyWindow else { return hiddenVolumeView }
        let volumeView: MPVolumeView
        if let existing = hiddenVolumeView {
            volumeView = existing
        } else {
            let created = MPVolumeView(frame: CGRect(x: 0, y: 0, width: 1, height: 1))
            created.alpha = 0.01
            created.isUserInteractionEnabled = false
            created.isAccessibilityElement = false
            created.accessibilityElementsHidden = true
            hiddenVolumeView = created
            volumeView = created
        }
        if volumeView.superview !== window {
            volumeView.removeFromSuperview()
            window.addSubview(volumeView)
        }
        return volumeView
    }
    #endif

    /// Drives the iOS hardware volume slider via the player-scoped `MPVolumeView` so right-edge volume swipes
    /// adjust real device output volume instead of trapping software gain below hardware volume.
    public static func setSystemVolume(_ value: Double) {
        #if os(iOS)
        let clamped = Float(min(max(value, 0.0), 1.0))
        let shouldAutoDetach = (volumeControlAttachCount == 0)
        guard let volumeView = ensureVolumeViewAttached() else { return }
        if let slider = volumeView.subviews.compactMap({ $0 as? UISlider }).first {
            slider.setValue(clamped, animated: false)
            slider.sendActions(for: .valueChanged)
        }
        if shouldAutoDetach {
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(150))
                if volumeControlAttachCount == 0 {
                    hiddenVolumeView?.removeFromSuperview()
                    hiddenVolumeView = nil
                }
            }
        }
        #else
        _ = value
        #endif
    }
}
