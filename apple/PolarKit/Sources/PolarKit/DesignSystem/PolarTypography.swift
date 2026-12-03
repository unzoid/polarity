import CoreText
import SwiftUI
import UIKit

/// Polarity Sans, the app's typeface (as `--font` in `src/styles/tokens.css`): five static weights, 400–800,
/// bundled under the SIL Open Font License 1.1 (`Resources/Fonts/PolaritySans-OFL.txt`, `PolaritySans-FONTLOG.txt`).
/// Every face's typographic family is "Polarity Sans", so weights resolve within it.
public enum PolarFont {
    static let faces = ["Regular", "Medium", "SemiBold", "Bold", "ExtraBold"]

    /// Registers the bundled faces for this process (once, at launch). A face that can't be found or registered
    /// leaves the system font in its place.
    @MainActor
    public static func register(in bundle: Bundle = .main) {
        for face in faces {
            guard let url = bundle.url(forResource: "PolaritySans-\(face)", withExtension: "ttf") else { continue }
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
        // OpenDyslexic, for subtitles (Settings → Subtitles → Font).
        for face in ["OpenDyslexic-Regular", "OpenDyslexic-Bold"] {
            guard let url = bundle.url(forResource: face, withExtension: "otf") else { continue }
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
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

    /// A UIKit font in Polarity Sans that scales with Dynamic Type like `style`.
    public static func uiFont(size: CGFloat, weight: UIFont.Weight, relativeTo style: UIFont.TextStyle = .body) -> UIFont {
        guard let font = UIFont(name: faceName(for: weight), size: size) else {
            return .systemFont(ofSize: size, weight: weight)
        }
        return UIFontMetrics(forTextStyle: style).scaledFont(for: font)
    }

    /// The system bars and controls SwiftUI draws with UIKit: navigation titles, tab labels, segmented controls.
    @MainActor
    static func applyUIKitAppearance() {
        let nav = UINavigationBar.appearance()
        nav.titleTextAttributes = [.font: uiFont(size: 17, weight: .semibold, relativeTo: .headline)]
        nav.largeTitleTextAttributes = [.font: uiFont(size: 34, weight: .bold, relativeTo: .largeTitle)]
        let tabFont = uiFont(size: 10, weight: .medium, relativeTo: .caption2)
        UITabBarItem.appearance().setTitleTextAttributes([.font: tabFont], for: .normal)
        UITabBarItem.appearance().setTitleTextAttributes([.font: tabFont], for: .selected)
        let segment = UISegmentedControl.appearance()
        segment.setTitleTextAttributes([.font: uiFont(size: 13, weight: .medium, relativeTo: .subheadline)], for: .normal)
        segment.setTitleTextAttributes([.font: uiFont(size: 13, weight: .semibold, relativeTo: .subheadline)], for: .selected)
        UIBarButtonItem.appearance().setTitleTextAttributes([.font: uiFont(size: 17, weight: .regular)], for: .normal)
    }
}

public extension Font {
    /// Polarity Sans at `size` (points at the default text size), scaling with Dynamic Type like `style`.
    static func polar(_ size: CGFloat, weight: Font.Weight = .regular, relativeTo style: Font.TextStyle = .body) -> Font {
        .custom(PolarFont.faceName(for: weight), size: size, relativeTo: style)
    }

    /// Polarity Sans in a text style's size (and weight, unless one is given), scaling with Dynamic Type.
    static func polar(_ style: Font.TextStyle, weight: Font.Weight? = nil) -> Font {
        let m = PolarFont.metrics(style)
        return .custom(PolarFont.faceName(for: weight ?? m.weight), size: m.size, relativeTo: style)
    }
}
