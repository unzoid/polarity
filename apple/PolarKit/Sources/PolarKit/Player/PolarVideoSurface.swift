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
    public init() {}

    public func makeUIView(context: Context) -> AVRoutePickerView {
        let picker = AVRoutePickerView(frame: .zero)
        picker.tintColor = .white
        picker.activeTintColor = UIColor(PolarColors.accent)
        picker.prioritizesVideoDevices = true
        return picker
    }

    public func updateUIView(_ uiView: AVRoutePickerView, context: Context) {}
}
