import AVKit
import SwiftUI
import UIKit

/// Embeds `PolarPlayerController.videoSurfaceView` (`PolarMpvSurfaceView` or `AVFallbackSurfaceView`)
/// directly inside a SwiftUI `ZStack` with zero transparent-WebView layering workarounds.
public struct PolarVideoSurface: UIViewRepresentable {
    public let surfaceView: UIView

    public init(surfaceView: UIView) {
        self.surfaceView = surfaceView
    }

    public func makeUIView(context: Context) -> UIView {
        let container = UIView(frame: .zero)
        container.backgroundColor = .black
        attach(surfaceView, to: container)
        return container
    }

    public func updateUIView(_ uiView: UIView, context: Context) {
        if surfaceView.superview !== uiView {
            uiView.subviews.forEach { $0.removeFromSuperview() }
            attach(surfaceView, to: uiView)
        }
    }

    private func attach(_ child: UIView, to container: UIView) {
        child.removeFromSuperview()
        child.frame = container.bounds
        child.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        container.addSubview(child)
    }
}

/// Native AirPlay route picker button (`AVRoutePickerView`).
public struct AirPlayRoutePicker: UIViewRepresentable {
    public var activeColor: Color

    public init(activeColor: Color = PolarColors.accent) {
        self.activeColor = activeColor
    }

    public func makeUIView(context: Context) -> AVRoutePickerView {
        let picker = AVRoutePickerView(frame: .zero)
        picker.tintColor = .white
        picker.activeTintColor = UIColor(activeColor)
        picker.prioritizesVideoDevices = true
        picker.accessibilityLabel = "AirPlay"
        return picker
    }

    public func updateUIView(_ uiView: AVRoutePickerView, context: Context) {
        uiView.activeTintColor = UIColor(activeColor)
    }
}

/// Native iOS scene-based orientation & screen brightness utilities for full-screen video playback.
@MainActor
public enum PlayerSceneUtilities {
    public static var activeWindowScene: UIWindowScene? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive }
            ?? UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
    }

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
}
