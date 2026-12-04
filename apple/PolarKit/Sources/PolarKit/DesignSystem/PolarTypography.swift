import CoreText
import SwiftUI
import UIKit

/// User-selected UI typeface preference (`Settings → Appearance → Font`).
public enum PolarFontFamily: String, Sendable, Equatable {
    case polarity
    case system
}

/// Polarity Sans, the app's typeface (as `--font` in `src/styles/tokens.css`): five static weights, 400–800,
/// bundled under the SIL Open Font License 1.1 (`Resources/Fonts/PolaritySans-OFL.txt`, `PolaritySans-FONTLOG.txt`).
/// Also registers OpenDyslexic for accessible subtitles (`Resources/Fonts/OpenDyslexic-OFL.txt`).
public enum PolarFont {
    public static let faces = ["Regular", "Medium", "SemiBold", "Bold", "ExtraBold"]
    public static let openDyslexicFaces = ["OpenDyslexic-Regular", "OpenDyslexic-Bold"]

    nonisolated(unsafe) private static var activeFamilyStorage: PolarFontFamily = .polarity
    nonisolated(unsafe) private static var registeredStorage: Set<String> = []

    public static var activeFamily: PolarFontFamily { activeFamilyStorage }
    public static var registeredFaces: Set<String> { registeredStorage }

    /// Registers the bundled Polarity Sans & OpenDyslexic faces for this process (idempotent, called at launch).
    /// Searches both bundle root and a `Fonts` subdirectory so flat Xcode resources and folder references both work.
    @MainActor
    public static func register(in bundle: Bundle = .main) {
        for face in faces {
            let name = "PolaritySans-\(face)"
            registerFont(resource: name, extension: "ttf", postScriptName: name, in: bundle)
        }
        for face in openDyslexicFaces {
            registerFont(resource: face, extension: "otf", postScriptName: face, in: bundle)
        }
        applyUIKitAppearance()
    }

    @MainActor
    private static func registerFont(resource: String, extension ext: String, postScriptName: String, in bundle: Bundle) {
        if UIFont(name: postScriptName, size: 12) != nil {
            registeredStorage.insert(postScriptName)
            return
        }
        let url = bundle.url(forResource: resource, withExtension: ext)
            ?? bundle.url(forResource: resource, withExtension: ext, subdirectory: "Fonts")
            ?? bundle.url(forResource: resource, withExtension: ext, subdirectory: "Resources/Fonts")
        guard let url else { return }
        var error: Unmanaged<CFError>?
        let ok = CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error)
        if ok || UIFont(name: postScriptName, size: 12) != nil {
            registeredStorage.insert(postScriptName)
        }
    }

    /// Returns whether a bundled font face is available to CoreText / UIKit in this process.
    @MainActor
    public static func isRegistered(_ postScriptName: String) -> Bool {
        if registeredStorage.contains(postScriptName) { return true }
        let available = UIFont(name: postScriptName, size: 12) != nil
        if available { registeredStorage.insert(postScriptName) }
        return available
    }

    /// Updates the active UI font family from `settings.uiFont` (`"polarity"`, `"system"`).
    @MainActor
    public static func applyFontPreference(_ preference: String) {
        let next: PolarFontFamily = preference.lowercased() == "system" ? .system : .polarity
        guard next != activeFamilyStorage else { return }
        activeFamilyStorage = next
        applyUIKitAppearance()
    }

    /// The PostScript name of the face nearest `weight` (lighter weights use Regular, heavier ExtraBold).
    public static func faceName(for weight: Font.Weight) -> String {
        switch weight {
        case .medium: return "PolaritySans-Medium"
        case .semibold: return "PolaritySans-SemiBold"
        case .bold: return "PolaritySans-Bold"
        case .heavy, .black: return "PolaritySans-ExtraBold"
        default: return "PolaritySans-Regular"
        }
    }

    public static func openDyslexicFaceName(bold: Bool = false) -> String {
        bold ? "OpenDyslexic-Bold" : "OpenDyslexic-Regular"
    }

    static func faceName(for weight: UIFont.Weight) -> String {
        switch weight {
        case .medium: return "PolaritySans-Medium"
        case .semibold: return "PolaritySans-SemiBold"
        case .bold: return "PolaritySans-Bold"
        case .heavy, .black: return "PolaritySans-ExtraBold"
        default: return "PolaritySans-Regular"
        }
    }

    /// The size and weight each text style has in the system font, so a style set in Polarity Sans keeps its
    /// place in the hierarchy (and scales with Dynamic Type from there).
    static func metrics(_ style: Font.TextStyle) -> (size: CGFloat, weight: Font.Weight) {
        switch style {
        case .largeTitle: return (34, .regular)
        case .title: return (28, .regular)
        case .title2: return (22, .regular)
        case .title3: return (20, .regular)
        case .headline: return (17, .semibold)
        case .body: return (17, .regular)
        case .callout: return (16, .regular)
        case .subheadline: return (15, .regular)
        case .footnote: return (13, .regular)
        case .caption: return (12, .regular)
        case .caption2: return (11, .regular)
        default: return (17, .regular)
        }
    }

    /// A UIKit font in Polarity Sans (or SF Pro when System font is chosen) that scales with Dynamic Type,
    /// optionally clamped to `maximumPointSize` so fixed-height bars never clip at AX Dynamic Type sizes.
    public static func uiFont(
        size: CGFloat,
        weight: UIFont.Weight,
        relativeTo style: UIFont.TextStyle = .body,
        maximumPointSize: CGFloat? = nil
    ) -> UIFont {
        let base: UIFont
        if activeFamilyStorage == .system {
            base = .systemFont(ofSize: size, weight: weight)
        } else {
            base = UIFont(name: faceName(for: weight), size: size) ?? .systemFont(ofSize: size, weight: weight)
        }
        let metrics = UIFontMetrics(forTextStyle: style)
        if let maximumPointSize {
            return metrics.scaledFont(for: base, maximumPointSize: maximumPointSize)
        }
        return metrics.scaledFont(for: base)
    }

    /// The system bars and controls SwiftUI draws with UIKit: navigation titles, tab labels, segmented controls.
    /// Gated to iOS so tvOS keeps its native 10-foot UI typography scale.
    @MainActor
    static func applyUIKitAppearance() {
        #if os(iOS)
        let nav = UINavigationBar.appearance()
        nav.titleTextAttributes = [.font: uiFont(size: 17, weight: .semibold, relativeTo: .headline, maximumPointSize: 22)]
        nav.largeTitleTextAttributes = [.font: uiFont(size: 34, weight: .bold, relativeTo: .largeTitle, maximumPointSize: 44)]

        let tabFont = uiFont(size: 10, weight: .medium, relativeTo: .caption2, maximumPointSize: 13)
        UITabBarItem.appearance().setTitleTextAttributes([.font: tabFont], for: .normal)
        UITabBarItem.appearance().setTitleTextAttributes([.font: tabFont], for: .selected)

        let segment = UISegmentedControl.appearance()
        segment.setTitleTextAttributes([.font: uiFont(size: 13, weight: .medium, relativeTo: .subheadline, maximumPointSize: 17)], for: .normal)
        segment.setTitleTextAttributes([.font: uiFont(size: 13, weight: .semibold, relativeTo: .subheadline, maximumPointSize: 17)], for: .selected)

        let barButtonFont = uiFont(size: 17, weight: .regular, relativeTo: .body, maximumPointSize: 22)
        UIBarButtonItem.appearance().setTitleTextAttributes([.font: barButtonFont], for: .normal)
        UIBarButtonItem.appearance().setTitleTextAttributes([.font: barButtonFont], for: .highlighted)
        #endif
    }
}

public extension Font {
    /// Polarity Sans at `size` (points at the default text size), scaling with Dynamic Type like `style`.
    static func polar(_ size: CGFloat, weight: Font.Weight = .regular, relativeTo style: Font.TextStyle = .body) -> Font {
        if PolarFont.activeFamily == .system {
            return .system(size: size, weight: weight)
        }
        return .custom(PolarFont.faceName(for: weight), size: size, relativeTo: style)
    }

    /// Polarity Sans in a text style's size (and weight, unless one is given), scaling with Dynamic Type.
    static func polar(_ style: Font.TextStyle, weight: Font.Weight? = nil) -> Font {
        let m = PolarFont.metrics(style)
        if PolarFont.activeFamily == .system {
            return .system(style, weight: weight ?? m.weight)
        }
        return .custom(PolarFont.faceName(for: weight ?? m.weight), size: m.size, relativeTo: style)
    }

    /// Bundled OpenDyslexic typeface for accessible subtitle rendering and Settings previews.
    static func openDyslexic(_ size: CGFloat, bold: Bool = false, relativeTo style: Font.TextStyle = .body) -> Font {
        .custom(PolarFont.openDyslexicFaceName(bold: bold), size: size, relativeTo: style)
    }
}
