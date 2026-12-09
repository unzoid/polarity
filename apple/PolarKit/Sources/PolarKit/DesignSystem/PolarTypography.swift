import CoreText
import SwiftUI
import UIKit

/// User-selected UI typeface preference (`Settings → Appearance → Font`).
public enum PolarFontFamily: String, Sendable, Equatable {
    case polarity
    case system
}

/// Semantic Polarity typography roles matching the iOS Design Parity Spec (`#20` Sec 3).
public enum PolarTextStyle: String, CaseIterable, Sendable {
    /// No-logo hero display headline (`34pt ExtraBold`, `-0.02em`).
    case display
    /// Navigation bar / top-level large title (`34pt Bold`, `-0.02em`).
    case largeTitle
    /// Standalone screen header (`25pt Bold`, `-0.012em`).
    case pageTitle
    /// Title detail / drawer heading (`26pt Bold`, `-0.02em`).
    case detailTitle
    /// Shelf / section heading (`20pt Bold`, line `24pt`, `-0.008em`).
    case section
    /// Card / row primary title (`15pt SemiBold`, `-0.005em`).
    case headline
    /// Body copy and synopses (`15pt Regular`, `1.4×` line height).
    case body
    /// Inline metadata and facts (`14.5pt Regular`).
    case meta
    /// Captions and compact labels (`12pt Medium`).
    case caption
    /// Section kickers and micro badges (`10.5pt SemiBold`, uppercase, `+0.06em`).
    case micro
    /// Hero primary & glass CTA buttons (`17pt SemiBold`).
    case heroButton
    /// Detail primary Play / Resume buttons (`18pt Bold`).
    case detailButton
    /// Filter / category glass chips (`15pt SemiBold`).
    case chip
    /// Tab bar labels (`10.5pt Medium`).
    case tabLabel

    public var size: CGFloat {
        switch self {
        case .display: 34
        case .largeTitle: 34
        case .pageTitle: 25
        case .detailTitle: 26
        case .section: 20
        case .headline: 15
        case .body: 15
        case .meta: 14.5
        case .caption: 12
        case .micro: 10.5
        case .heroButton: 17
        case .detailButton: 18
        case .chip: 15
        case .tabLabel: 10.5
        }
    }

    public var weight: Font.Weight {
        switch self {
        case .display: .heavy
        case .largeTitle, .pageTitle, .detailTitle, .section, .detailButton: .bold
        case .headline, .micro, .heroButton, .chip: .semibold
        case .caption, .tabLabel: .medium
        case .body, .meta: .regular
        }
    }

    /// Optical letter spacing in points (`em × baseSize`).
    /// Positive `.micro` tracking (`0.63`) is suppressed to `0` when Arabic script is active so
    /// cursive glyphs never detach.
    public var tracking: CGFloat {
        resolvedTracking(isArabicScript: PolarL10n.isArabicScriptActive)
    }

    /// Optical letter spacing for an explicit script flag (`0` for `.micro` under Arabic script).
    public func resolvedTracking(isArabicScript: Bool) -> CGFloat {
        switch self {
        case .display: -0.68
        case .largeTitle: -0.68
        case .pageTitle: -0.30
        case .detailTitle: -0.52
        case .section: -0.16
        case .headline: -0.075
        case .micro: isArabicScript ? 0 : 0.63
        case .detailButton: -0.18
        case .body, .meta, .caption, .heroButton, .chip, .tabLabel: 0
        }
    }

    /// Extra vertical spacing between lines in points.
    public var lineSpacing: CGFloat {
        switch self {
        case .section: 2
        case .body: 4
        case .meta: 1.5
        default: 0
        }
    }

    public var textStyle: Font.TextStyle {
        switch self {
        case .display, .largeTitle: .largeTitle
        case .pageTitle, .detailTitle: .title2
        case .section: .title3
        case .headline, .heroButton, .detailButton: .headline
        case .body: .body
        case .meta, .chip: .subheadline
        case .caption: .caption
        case .micro, .tabLabel: .caption2
        }
    }

    public var isUppercase: Bool {
        self == .micro
    }
}

/// Polarity Sans, the app's typeface (as `--font` in `src/styles/tokens.css`): five static weights, 400–800,
/// bundled under the SIL Open Font License 1.1 (`Resources/Fonts/PolaritySans-OFL.txt`, `PolaritySans-FONTLOG.txt`).
/// Also registers OpenDyslexic for accessible subtitles (`Resources/Fonts/OpenDyslexic-OFL.txt`).
public enum PolarFont {
    public static let faces = ["Regular", "Medium", "SemiBold", "Bold", "ExtraBold"]
    public static let openDyslexicFaces = ["OpenDyslexic-Regular", "OpenDyslexic-Bold"]

    private static let lock = NSLock()
    nonisolated(unsafe) private static var activeFamilyStorage: PolarFontFamily = .polarity
    nonisolated(unsafe) private static var registeredStorage: Set<String> = []
    nonisolated(unsafe) private static var missingStorage: Set<String> = []

    public static var activeFamily: PolarFontFamily {
        lock.lock()
        defer { lock.unlock() }
        return activeFamilyStorage
    }

    public static var registeredFaces: Set<String> {
        lock.lock()
        defer { lock.unlock() }
        return registeredStorage
    }

    /// Registers the bundled Polarity Sans & OpenDyslexic faces for this process (idempotent, called at launch).
    /// Searches both bundle root and a `Fonts` subdirectory so flat Xcode resources and folder references both work.
    @MainActor
    public static func register(in bundle: Bundle = .main) {
        lock.lock()
        missingStorage.removeAll()
        lock.unlock()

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
            markRegistered(postScriptName)
            return
        }
        let url = bundle.url(forResource: resource, withExtension: ext)
            ?? bundle.url(forResource: resource, withExtension: ext, subdirectory: "Fonts")
            ?? bundle.url(forResource: resource, withExtension: ext, subdirectory: "Resources/Fonts")
        guard let url else { return }
        var error: Unmanaged<CFError>?
        let ok = CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error)
        if ok || UIFont(name: postScriptName, size: 12) != nil {
            markRegistered(postScriptName)
        }
    }

    private static func markRegistered(_ postScriptName: String) {
        lock.lock()
        registeredStorage.insert(postScriptName)
        missingStorage.remove(postScriptName)
        lock.unlock()
    }

    /// Thread-safe check for whether a bundled font face is registered in CoreText / UIKit.
    /// Caches lookups so missing faces (e.g. tvOS or Xcode Previews) cleanly fall back to weighted system fonts.
    public static func isFaceAvailable(_ postScriptName: String) -> Bool {
        lock.lock()
        if registeredStorage.contains(postScriptName) {
            lock.unlock()
            return true
        }
        if missingStorage.contains(postScriptName) {
            lock.unlock()
            return false
        }
        lock.unlock()

        let available = UIFont(name: postScriptName, size: 12) != nil
        lock.lock()
        if available {
            registeredStorage.insert(postScriptName)
        } else {
            missingStorage.insert(postScriptName)
        }
        lock.unlock()
        return available
    }

    /// Returns whether a bundled font face is available to CoreText / UIKit in this process.
    @MainActor
    public static func isRegistered(_ postScriptName: String) -> Bool {
        isFaceAvailable(postScriptName)
    }

    /// Updates the active UI font family from `settings.uiFont` (`"polarity"`, `"system"`).
    @MainActor
    public static func applyFontPreference(_ preference: String) {
        let next: PolarFontFamily = preference.lowercased() == "system" ? .system : .polarity
        lock.lock()
        let changed = next != activeFamilyStorage
        if changed {
            activeFamilyStorage = next
        }
        lock.unlock()
        guard changed else { return }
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

    static func uiTextStyle(_ style: Font.TextStyle) -> UIFont.TextStyle {
        switch style {
        case .largeTitle:
            #if os(tvOS)
            return .title1
            #else
            return .largeTitle
            #endif
        case .title: return .title1
        case .title2: return .title2
        case .title3: return .title3
        case .headline: return .headline
        case .subheadline: return .subheadline
        case .body: return .body
        case .callout: return .callout
        case .footnote: return .footnote
        case .caption: return .caption1
        case .caption2: return .caption2
        @unknown default: return .body
        }
    }

    static func contentSizeCategory(for dynamicTypeSize: DynamicTypeSize) -> UIContentSizeCategory {
        switch dynamicTypeSize {
        case .xSmall: .extraSmall
        case .small: .small
        case .medium: .medium
        case .large: .large
        case .xLarge: .extraLarge
        case .xxLarge: .extraExtraLarge
        case .xxxLarge: .extraExtraExtraLarge
        case .accessibility1: .accessibilityMedium
        case .accessibility2: .accessibilityLarge
        case .accessibility3: .accessibilityExtraLarge
        case .accessibility4: .accessibilityExtraExtraLarge
        case .accessibility5: .accessibilityExtraExtraExtraLarge
        @unknown default: .large
        }
    }

    /// Builds a Dynamic-Type-scaled system `Font` using `UIFontMetrics`, preserving exact `Font.Weight`
    /// and respecting both system Dynamic Type and SwiftUI `.dynamicTypeSize(...)` caps.
    static func scaledSystemFont(
        size: CGFloat,
        weight: Font.Weight,
        relativeTo style: Font.TextStyle,
        dynamicTypeSize: DynamicTypeSize? = nil
    ) -> Font {
        let metrics = UIFontMetrics(forTextStyle: uiTextStyle(style))
        let scaledSize: CGFloat
        if let dynamicTypeSize {
            let traits = UITraitCollection(preferredContentSizeCategory: contentSizeCategory(for: dynamicTypeSize))
            scaledSize = metrics.scaledValue(for: size, compatibleWith: traits)
        } else {
            scaledSize = metrics.scaledValue(for: size)
        }
        return .system(size: scaledSize, weight: weight)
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
        if activeFamily == .system {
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

    /// The system bars and controls SwiftUI draws with UIKit: navigation titles, segmented controls, bar buttons.
    /// Gated to iOS so tvOS keeps its native 10-foot UI typography scale; leaves iOS 26 Liquid Glass tab bar intact.
    @MainActor
    static func applyUIKitAppearance() {
        #if os(iOS)
        let nav = UINavigationBar.appearance()
        let inlineFont = uiFont(size: 17, weight: .semibold, relativeTo: .headline, maximumPointSize: 22)
        let largeFont = uiFont(size: 34, weight: .bold, relativeTo: .largeTitle, maximumPointSize: 44)
        let inlineAttrs: [NSAttributedString.Key: Any] = [.font: inlineFont]
        let largeAttrs: [NSAttributedString.Key: Any] = [
            .font: largeFont,
            .kern: -0.02 * largeFont.pointSize,
        ]
        nav.titleTextAttributes = inlineAttrs
        nav.largeTitleTextAttributes = largeAttrs

        let standard = UINavigationBarAppearance()
        standard.configureWithDefaultBackground()
        standard.titleTextAttributes = inlineAttrs
        standard.largeTitleTextAttributes = largeAttrs
        nav.standardAppearance = standard

        let scrollEdge = UINavigationBarAppearance()
        scrollEdge.configureWithTransparentBackground()
        scrollEdge.titleTextAttributes = inlineAttrs
        scrollEdge.largeTitleTextAttributes = largeAttrs
        nav.scrollEdgeAppearance = scrollEdge

        // Keep iOS 26 Liquid Glass floating tab bar typography native so morphing and search expansion stay fluid.
        if #unavailable(iOS 26.0) {
            let tabFont = uiFont(size: 10.5, weight: .medium, relativeTo: .caption2, maximumPointSize: 13.5)
            UITabBarItem.appearance().setTitleTextAttributes([.font: tabFont], for: .normal)
            UITabBarItem.appearance().setTitleTextAttributes([.font: tabFont], for: .selected)
        }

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
    /// Falls back cleanly to a `UIFontMetrics`-scaled system font preserving `weight` when System font is selected
    /// or when Polarity Sans is not registered in the current target (e.g. tvOS or Previews).
    static func polar(
        _ size: CGFloat,
        weight: Font.Weight = .regular,
        relativeTo style: Font.TextStyle = .body
    ) -> Font {
        polar(size, weight: weight, relativeTo: style, family: PolarFont.activeFamily, dynamicTypeSize: nil)
    }

    static func polar(
        _ size: CGFloat,
        weight: Font.Weight = .regular,
        relativeTo style: Font.TextStyle = .body,
        family: PolarFontFamily,
        dynamicTypeSize: DynamicTypeSize? = nil
    ) -> Font {
        if family == .system {
            return PolarFont.scaledSystemFont(
                size: size,
                weight: weight,
                relativeTo: style,
                dynamicTypeSize: dynamicTypeSize
            )
        }
        let face = PolarFont.faceName(for: weight)
        guard PolarFont.isFaceAvailable(face) else {
            return PolarFont.scaledSystemFont(
                size: size,
                weight: weight,
                relativeTo: style,
                dynamicTypeSize: dynamicTypeSize
            )
        }
        return .custom(face, size: size, relativeTo: style)
    }

    /// Polarity Sans in a text style's size (and weight, unless one is given), scaling with Dynamic Type.
    static func polar(_ style: Font.TextStyle, weight: Font.Weight? = nil) -> Font {
        polar(style, weight: weight, family: PolarFont.activeFamily)
    }

    static func polar(_ style: Font.TextStyle, weight: Font.Weight? = nil, family: PolarFontFamily) -> Font {
        let m = PolarFont.metrics(style)
        let resolvedWeight = weight ?? m.weight
        if family == .system {
            return .system(style, weight: resolvedWeight)
        }
        let face = PolarFont.faceName(for: resolvedWeight)
        guard PolarFont.isFaceAvailable(face) else {
            return .system(style, weight: resolvedWeight)
        }
        return .custom(face, size: m.size, relativeTo: style)
    }

    /// Bundled OpenDyslexic typeface for accessible subtitle rendering and Settings previews.
    static func openDyslexic(_ size: CGFloat, bold: Bool = false, relativeTo style: Font.TextStyle = .body) -> Font {
        let face = PolarFont.openDyslexicFaceName(bold: bold)
        guard PolarFont.isFaceAvailable(face) else {
            return PolarFont.scaledSystemFont(size: size, weight: bold ? .bold : .regular, relativeTo: style)
        }
        return .custom(face, size: size, relativeTo: style)
    }
}

private struct PolarTextStyleModifier: ViewModifier {
    let style: PolarTextStyle
    @Environment(\.polarFontFamily) private var fontFamily
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.polarL10n) private var l10n
    @Environment(\.locale) private var locale

    func body(content: Content) -> some View {
        let font = Font.polar(
            style.size,
            weight: style.weight,
            relativeTo: style.textStyle,
            family: fontFamily,
            dynamicTypeSize: dynamicTypeSize
        )
        let isArabic = l10n.isArabicScript || PolarL10n.isArabicLocale(locale)
        let styled = content
            .font(font)
            .tracking(style.resolvedTracking(isArabicScript: isArabic))
            .lineSpacing(style.lineSpacing)
        if style.isUppercase && !isArabic {
            styled.textCase(.uppercase)
        } else {
            styled
        }
    }
}

public extension View {
    /// Applies Polarity's semantic text role (font, Dynamic Type scaling, optical tracking, line spacing,
    /// and uppercase transform for `.micro`), updating live with font-family and Dynamic Type changes.
    func polarText(_ style: PolarTextStyle) -> some View {
        modifier(PolarTextStyleModifier(style: style))
    }
}
