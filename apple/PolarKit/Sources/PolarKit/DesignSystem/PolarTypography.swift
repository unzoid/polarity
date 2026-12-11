import CoreText
import Observation
import os
import SwiftUI
import UIKit

/// User-selected UI typeface preference (`Settings → Appearance → Font`).
public enum PolarFontFamily: String, Hashable, Sendable {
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

    private enum FontWeightKey: UInt8, Hashable, Sendable {
        case ultraLight, thin, light, regular, medium, semibold, bold, heavy, black

        init(_ weight: Font.Weight) {
            switch weight {
            case .ultraLight: self = .ultraLight
            case .thin: self = .thin
            case .light: self = .light
            case .regular: self = .regular
            case .medium: self = .medium
            case .semibold: self = .semibold
            case .bold: self = .bold
            case .heavy: self = .heavy
            case .black: self = .black
            default: self = .regular
            }
        }
    }

    private enum ContentSizeCategoryKey: UInt8, Hashable, Sendable {
        case systemDefault = 0
        case xSmall, small, medium, large, xLarge, xxLarge, xxxLarge
        case accessibility1, accessibility2, accessibility3, accessibility4, accessibility5

        init(_ dynamicTypeSize: DynamicTypeSize?) {
            guard let dynamicTypeSize else {
                self = .systemDefault
                return
            }
            switch dynamicTypeSize {
            case .xSmall: self = .xSmall
            case .small: self = .small
            case .medium: self = .medium
            case .large: self = .large
            case .xLarge: self = .xLarge
            case .xxLarge: self = .xxLarge
            case .xxxLarge: self = .xxxLarge
            case .accessibility1: self = .accessibility1
            case .accessibility2: self = .accessibility2
            case .accessibility3: self = .accessibility3
            case .accessibility4: self = .accessibility4
            case .accessibility5: self = .accessibility5
            @unknown default: self = .large
            }
        }
    }

    private struct FontCacheKey: Hashable, Sendable {
        let family: PolarFontFamily
        let sizeBits: UInt64
        let weight: FontWeightKey
        let style: Font.TextStyle
        let category: ContentSizeCategoryKey
    }

    private struct TextStyleFontKey: Hashable, Sendable {
        let family: PolarFontFamily
        let style: Font.TextStyle
        let weight: FontWeightKey
    }

    private struct OpenDyslexicFontKey: Hashable, Sendable {
        let sizeBits: UInt64
        let bold: Bool
        let style: Font.TextStyle
    }

    private struct UIFontCacheKey: Hashable, Sendable {
        let family: PolarFontFamily
        let sizeBits: UInt64
        let weightRawBits: UInt64
        let style: UIFont.TextStyle
        let maxPointSizeBits: UInt64?
        let category: UIContentSizeCategory?
    }

    private struct LockedState: Sendable {
        var activeFamily: PolarFontFamily = .polarity
        var registered: Set<String> = []
        var missing: Set<String> = []
        var uiFontMetrics: [UIFont.TextStyle: UIFontMetrics] = [:]
        var traitCollections: [UIContentSizeCategory: UITraitCollection] = [:]
        var resolvedFonts: [FontCacheKey: Font] = [:]
        var resolvedStyleFonts: [TextStyleFontKey: Font] = [:]
        var resolvedOpenDyslexicFonts: [OpenDyslexicFontKey: Font] = [:]
        var resolvedUIFonts: [UIFontCacheKey: UIFont] = [:]
    }

    private static let fontCacheLimit = 1024
    private static let lockedState = OSAllocatedUnfairLock(initialState: LockedState())

    /// Lightweight `@Observable` `@MainActor` box holding the active UI font family so every
    /// `.font(.polar(...))` call site evaluated inside SwiftUI `body` automatically re-renders live
    /// when `Settings → Appearance → Font` switches between Polarity Sans and System without
    /// sacrificing 120Hz lock-free dictionary cache hits.
    @Observable
    @MainActor
    public final class FontFamilyState {
        public fileprivate(set) var activeFamily: PolarFontFamily = .polarity

        fileprivate init() {}
    }

    @MainActor
    public static let observableState = FontFamilyState()

    /// Lock-free `@MainActor` cache serving SwiftUI `body` renders at 120Hz without lock contention
    /// or per-render `UIFontMetrics` / `UITraitCollection` allocations.
    @MainActor
    private enum MainActorCache {
        static var activeFamily: PolarFontFamily {
            PolarFont.observableState.activeFamily
        }
        static var faceAvailability: [String: Bool] = [:]
        static var uiFontMetrics: [UIFont.TextStyle: UIFontMetrics] = [:]
        static var traitCollections: [UIContentSizeCategory: UITraitCollection] = [:]
        static var resolvedFonts: [FontCacheKey: Font] = [:]
        static var resolvedStyleFonts: [TextStyleFontKey: Font] = [:]
        static var resolvedOpenDyslexicFonts: [OpenDyslexicFontKey: Font] = [:]
        static var resolvedUIFonts: [UIFontCacheKey: UIFont] = [:]
        static var didInstallCategoryObserver = false
        static var categoryObserver: (any NSObjectProtocol)?

        static func installObserverIfNeeded() {
            guard !didInstallCategoryObserver else { return }
            didInstallCategoryObserver = true
            categoryObserver = NotificationCenter.default.addObserver(
                forName: UIContentSizeCategory.didChangeNotification,
                object: nil,
                queue: .main
            ) { _ in
                MainActor.assumeIsolated {
                    MainActorCache.invalidateDynamicTypeCaches()
                }
            }
        }

        static func invalidateDynamicTypeCaches() {
            resolvedFonts.removeAll(keepingCapacity: true)
            resolvedOpenDyslexicFonts.removeAll(keepingCapacity: true)
            resolvedUIFonts.removeAll(keepingCapacity: true)
            PolarFont.lockedState.withLock { state in
                state.resolvedFonts.removeAll(keepingCapacity: true)
                state.resolvedOpenDyslexicFonts.removeAll(keepingCapacity: true)
                state.resolvedUIFonts.removeAll(keepingCapacity: true)
            }
        }

        static func invalidateAllForRegistration() {
            faceAvailability.removeAll(keepingCapacity: true)
            resolvedFonts.removeAll(keepingCapacity: true)
            resolvedStyleFonts.removeAll(keepingCapacity: true)
            resolvedOpenDyslexicFonts.removeAll(keepingCapacity: true)
            resolvedUIFonts.removeAll(keepingCapacity: true)
        }

        static func metrics(for style: UIFont.TextStyle) -> UIFontMetrics {
            if let cached = uiFontMetrics[style] {
                return cached
            }
            let created = UIFontMetrics(forTextStyle: style)
            uiFontMetrics[style] = created
            return created
        }

        static func traitCollection(for category: UIContentSizeCategory) -> UITraitCollection {
            if let cached = traitCollections[category] {
                return cached
            }
            let created = UITraitCollection(preferredContentSizeCategory: category)
            traitCollections[category] = created
            return created
        }

        static func isFaceAvailable(_ postScriptName: String) -> Bool {
            if let cached = faceAvailability[postScriptName] {
                return cached
            }
            let available = PolarFont.lockedIsFaceAvailable(postScriptName)
            faceAvailability[postScriptName] = available
            return available
        }

        static func scaledSystemFont(
            size: CGFloat,
            weight: Font.Weight,
            relativeTo style: Font.TextStyle,
            dynamicTypeSize: DynamicTypeSize?
        ) -> Font {
            let metricsObj = metrics(for: PolarFont.uiTextStyle(style))
            let scaledSize: CGFloat
            if let dynamicTypeSize {
                let traits = traitCollection(for: PolarFont.contentSizeCategory(for: dynamicTypeSize))
                scaledSize = metricsObj.scaledValue(for: size, compatibleWith: traits)
            } else {
                scaledSize = metricsObj.scaledValue(for: size)
            }
            return .system(size: scaledSize, weight: weight)
        }

        static func resolvedFont(
            size: CGFloat,
            weight: Font.Weight,
            relativeTo style: Font.TextStyle,
            family: PolarFontFamily?,
            dynamicTypeSize: DynamicTypeSize?
        ) -> Font {
            installObserverIfNeeded()
            let resolvedFamily = family ?? activeFamily
            let key = FontCacheKey(
                family: resolvedFamily,
                sizeBits: Double(size).bitPattern,
                weight: FontWeightKey(weight),
                style: style,
                category: ContentSizeCategoryKey(dynamicTypeSize)
            )
            if let cached = resolvedFonts[key] {
                return cached
            }
            let font: Font
            if resolvedFamily == .system {
                font = scaledSystemFont(
                    size: size,
                    weight: weight,
                    relativeTo: style,
                    dynamicTypeSize: dynamicTypeSize
                )
            } else {
                let face = PolarFont.faceName(for: weight)
                if isFaceAvailable(face) {
                    font = .custom(face, size: size, relativeTo: style)
                } else {
                    font = scaledSystemFont(
                        size: size,
                        weight: weight,
                        relativeTo: style,
                        dynamicTypeSize: dynamicTypeSize
                    )
                }
            }
            if resolvedFonts.count >= PolarFont.fontCacheLimit {
                resolvedFonts.removeAll(keepingCapacity: true)
            }
            resolvedFonts[key] = font
            return font
        }

        static func resolvedStyleFont(
            style: Font.TextStyle,
            weight: Font.Weight?,
            family: PolarFontFamily?
        ) -> Font {
            let resolvedFamily = family ?? activeFamily
            let m = PolarFont.metrics(style)
            let resolvedWeight = weight ?? m.weight
            let key = TextStyleFontKey(
                family: resolvedFamily,
                style: style,
                weight: FontWeightKey(resolvedWeight)
            )
            if let cached = resolvedStyleFonts[key] {
                return cached
            }
            let font: Font
            if resolvedFamily == .system {
                font = .system(style, weight: resolvedWeight)
            } else {
                let face = PolarFont.faceName(for: resolvedWeight)
                if isFaceAvailable(face) {
                    font = .custom(face, size: m.size, relativeTo: style)
                } else {
                    font = .system(style, weight: resolvedWeight)
                }
            }
            if resolvedStyleFonts.count >= PolarFont.fontCacheLimit {
                resolvedStyleFonts.removeAll(keepingCapacity: true)
            }
            resolvedStyleFonts[key] = font
            return font
        }

        static func resolvedOpenDyslexicFont(
            size: CGFloat,
            bold: Bool,
            relativeTo style: Font.TextStyle
        ) -> Font {
            installObserverIfNeeded()
            let key = OpenDyslexicFontKey(
                sizeBits: Double(size).bitPattern,
                bold: bold,
                style: style
            )
            if let cached = resolvedOpenDyslexicFonts[key] {
                return cached
            }
            let face = PolarFont.openDyslexicFaceName(bold: bold)
            let font: Font
            if isFaceAvailable(face) {
                font = .custom(face, size: size, relativeTo: style)
            } else {
                font = scaledSystemFont(
                    size: size,
                    weight: bold ? .bold : .regular,
                    relativeTo: style,
                    dynamicTypeSize: nil
                )
            }
            if resolvedOpenDyslexicFonts.count >= PolarFont.fontCacheLimit {
                resolvedOpenDyslexicFonts.removeAll(keepingCapacity: true)
            }
            resolvedOpenDyslexicFonts[key] = font
            return font
        }

        static func resolvedUIFont(
            size: CGFloat,
            weight: UIFont.Weight,
            relativeTo style: UIFont.TextStyle,
            maximumPointSize: CGFloat?
        ) -> UIFont {
            installObserverIfNeeded()
            let family = activeFamily
            let key = UIFontCacheKey(
                family: family,
                sizeBits: Double(size).bitPattern,
                weightRawBits: Double(weight.rawValue).bitPattern,
                style: style,
                maxPointSizeBits: maximumPointSize.map { Double($0).bitPattern },
                category: nil
            )
            if let cached = resolvedUIFonts[key] {
                return cached
            }
            let base: UIFont
            if family == .system {
                base = .systemFont(ofSize: size, weight: weight)
            } else {
                let face = PolarFont.faceName(for: weight)
                base = (isFaceAvailable(face) ? UIFont(name: face, size: size) : nil)
                    ?? .systemFont(ofSize: size, weight: weight)
            }
            let metricsObj = metrics(for: style)
            let scaled: UIFont
            if let maximumPointSize {
                scaled = metricsObj.scaledFont(for: base, maximumPointSize: maximumPointSize)
            } else {
                scaled = metricsObj.scaledFont(for: base)
            }
            if resolvedUIFonts.count >= PolarFont.fontCacheLimit {
                resolvedUIFonts.removeAll(keepingCapacity: true)
            }
            resolvedUIFonts[key] = scaled
            return scaled
        }
    }

    public static var activeFamily: PolarFontFamily {
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                MainActorCache.activeFamily
            }
        }
        return lockedState.withLock { $0.activeFamily }
    }

    public static var registeredFaces: Set<String> {
        lockedState.withLock { $0.registered }
    }

    /// Registers the bundled Polarity Sans & OpenDyslexic faces for this process (idempotent, called at launch).
    /// Searches both bundle root and a `Fonts` subdirectory so flat Xcode resources and folder references both work.
    @MainActor
    public static func register(in bundle: Bundle = .main) {
        MainActorCache.installObserverIfNeeded()
        lockedState.withLock { state in
            state.missing.removeAll()
            state.resolvedFonts.removeAll(keepingCapacity: true)
            state.resolvedStyleFonts.removeAll(keepingCapacity: true)
            state.resolvedOpenDyslexicFonts.removeAll(keepingCapacity: true)
            state.resolvedUIFonts.removeAll(keepingCapacity: true)
        }
        MainActorCache.invalidateAllForRegistration()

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
            ?? Bundle.module.url(forResource: resource, withExtension: ext)
            ?? Bundle.module.url(forResource: resource, withExtension: ext, subdirectory: "Fonts")
        guard let url else { return }
        var error: Unmanaged<CFError>?
        let ok = CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error)
        if ok || UIFont(name: postScriptName, size: 12) != nil {
            markRegistered(postScriptName)
        }
    }

    @MainActor
    private static func markRegistered(_ postScriptName: String) {
        lockedState.withLock { state in
            state.registered.insert(postScriptName)
            state.missing.remove(postScriptName)
        }
        MainActorCache.faceAvailability[postScriptName] = true
    }

    private static func lockedIsFaceAvailable(_ postScriptName: String) -> Bool {
        let cached: Bool? = lockedState.withLock { state in
            if state.registered.contains(postScriptName) { return true }
            if state.missing.contains(postScriptName) { return false }
            return nil
        }
        if let cached { return cached }

        let available = UIFont(name: postScriptName, size: 12) != nil
        lockedState.withLock { state in
            if available {
                _ = state.registered.insert(postScriptName)
            } else {
                _ = state.missing.insert(postScriptName)
            }
        }
        return available
    }

    /// Thread-safe check for whether a bundled font face is registered in CoreText / UIKit.
    /// Caches lookups so missing faces (e.g. Xcode Previews) cleanly fall back to weighted system fonts.
    public static func isFaceAvailable(_ postScriptName: String) -> Bool {
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                MainActorCache.isFaceAvailable(postScriptName)
            }
        }
        return lockedIsFaceAvailable(postScriptName)
    }

    /// Returns whether a bundled font face is available to CoreText / UIKit in this process.
    @MainActor
    public static func isRegistered(_ postScriptName: String) -> Bool {
        MainActorCache.isFaceAvailable(postScriptName)
    }

    /// Updates the active UI font family from `settings.uiFont` (`"polarity"`, `"system"`).
    @MainActor
    public static func applyFontPreference(_ preference: String) {
        let next: PolarFontFamily = preference.lowercased() == "system" ? .system : .polarity
        let changed = lockedState.withLock { state -> Bool in
            let diff = next != state.activeFamily
            if diff {
                state.activeFamily = next
            }
            return diff
        }
        if observableState.activeFamily != next {
            observableState.activeFamily = next
        }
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

    private static func lockedMetrics(for style: UIFont.TextStyle) -> UIFontMetrics {
        lockedState.withLock { state in
            if let cached = state.uiFontMetrics[style] {
                return cached
            }
            let created = UIFontMetrics(forTextStyle: style)
            state.uiFontMetrics[style] = created
            return created
        }
    }

    private static func lockedTraitCollection(for category: UIContentSizeCategory) -> UITraitCollection {
        lockedState.withLock { state in
            if let cached = state.traitCollections[category] {
                return cached
            }
            let created = UITraitCollection(preferredContentSizeCategory: category)
            state.traitCollections[category] = created
            return created
        }
    }

    /// Builds a Dynamic-Type-scaled system `Font` using cached `UIFontMetrics` and `UITraitCollection`,
    /// preserving exact `Font.Weight` and respecting both system Dynamic Type and SwiftUI `.dynamicTypeSize(...)` caps.
    static func scaledSystemFont(
        size: CGFloat,
        weight: Font.Weight,
        relativeTo style: Font.TextStyle,
        dynamicTypeSize: DynamicTypeSize? = nil
    ) -> Font {
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                MainActorCache.scaledSystemFont(
                    size: size,
                    weight: weight,
                    relativeTo: style,
                    dynamicTypeSize: dynamicTypeSize
                )
            }
        }
        let metricsObj = lockedMetrics(for: uiTextStyle(style))
        let scaledSize: CGFloat
        if let dynamicTypeSize {
            let traits = lockedTraitCollection(for: contentSizeCategory(for: dynamicTypeSize))
            scaledSize = metricsObj.scaledValue(for: size, compatibleWith: traits)
        } else {
            scaledSize = metricsObj.scaledValue(for: size)
        }
        return .system(size: scaledSize, weight: weight)
    }

    static func resolvedFont(
        size: CGFloat,
        weight: Font.Weight,
        relativeTo style: Font.TextStyle,
        family: PolarFontFamily?,
        dynamicTypeSize: DynamicTypeSize?
    ) -> Font {
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                MainActorCache.resolvedFont(
                    size: size,
                    weight: weight,
                    relativeTo: style,
                    family: family,
                    dynamicTypeSize: dynamicTypeSize
                )
            }
        }
        let categoryKey = ContentSizeCategoryKey(dynamicTypeSize)
        let weightKey = FontWeightKey(weight)
        let sizeBits = Double(size).bitPattern
        let (resolvedFamily, cached): (PolarFontFamily, Font?) = lockedState.withLock { state in
            let fam = family ?? state.activeFamily
            let key = FontCacheKey(
                family: fam,
                sizeBits: sizeBits,
                weight: weightKey,
                style: style,
                category: categoryKey
            )
            return (fam, state.resolvedFonts[key])
        }
        if let cached { return cached }

        let font: Font
        if resolvedFamily == .system {
            font = scaledSystemFont(
                size: size,
                weight: weight,
                relativeTo: style,
                dynamicTypeSize: dynamicTypeSize
            )
        } else {
            let face = faceName(for: weight)
            if lockedIsFaceAvailable(face) {
                font = .custom(face, size: size, relativeTo: style)
            } else {
                font = scaledSystemFont(
                    size: size,
                    weight: weight,
                    relativeTo: style,
                    dynamicTypeSize: dynamicTypeSize
                )
            }
        }

        let key = FontCacheKey(
            family: resolvedFamily,
            sizeBits: sizeBits,
            weight: weightKey,
            style: style,
            category: categoryKey
        )
        lockedState.withLock { state in
            if state.resolvedFonts.count >= fontCacheLimit {
                state.resolvedFonts.removeAll(keepingCapacity: true)
            }
            state.resolvedFonts[key] = font
        }
        return font
    }

    static func resolvedStyleFont(
        style: Font.TextStyle,
        weight: Font.Weight?,
        family: PolarFontFamily?
    ) -> Font {
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                MainActorCache.resolvedStyleFont(style: style, weight: weight, family: family)
            }
        }
        let m = metrics(style)
        let resolvedWeight = weight ?? m.weight
        let weightKey = FontWeightKey(resolvedWeight)
        let (resolvedFamily, cached): (PolarFontFamily, Font?) = lockedState.withLock { state in
            let fam = family ?? state.activeFamily
            let key = TextStyleFontKey(family: fam, style: style, weight: weightKey)
            return (fam, state.resolvedStyleFonts[key])
        }
        if let cached { return cached }

        let font: Font
        if resolvedFamily == .system {
            font = .system(style, weight: resolvedWeight)
        } else {
            let face = faceName(for: resolvedWeight)
            if lockedIsFaceAvailable(face) {
                font = .custom(face, size: m.size, relativeTo: style)
            } else {
                font = .system(style, weight: resolvedWeight)
            }
        }

        let key = TextStyleFontKey(family: resolvedFamily, style: style, weight: weightKey)
        lockedState.withLock { state in
            if state.resolvedStyleFonts.count >= fontCacheLimit {
                state.resolvedStyleFonts.removeAll(keepingCapacity: true)
            }
            state.resolvedStyleFonts[key] = font
        }
        return font
    }

    static func resolvedOpenDyslexicFont(
        size: CGFloat,
        bold: Bool,
        relativeTo style: Font.TextStyle
    ) -> Font {
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                MainActorCache.resolvedOpenDyslexicFont(size: size, bold: bold, relativeTo: style)
            }
        }
        let key = OpenDyslexicFontKey(sizeBits: Double(size).bitPattern, bold: bold, style: style)
        if let cached = lockedState.withLock({ $0.resolvedOpenDyslexicFonts[key] }) {
            return cached
        }
        let face = openDyslexicFaceName(bold: bold)
        let font: Font
        if lockedIsFaceAvailable(face) {
            font = .custom(face, size: size, relativeTo: style)
        } else {
            font = scaledSystemFont(size: size, weight: bold ? .bold : .regular, relativeTo: style)
        }
        lockedState.withLock { state in
            if state.resolvedOpenDyslexicFonts.count >= fontCacheLimit {
                state.resolvedOpenDyslexicFonts.removeAll(keepingCapacity: true)
            }
            state.resolvedOpenDyslexicFonts[key] = font
        }
        return font
    }

    /// The size and weight each text style has in the system font, so a style set in Polarity Sans keeps its
    /// place in the hierarchy (and scales with Dynamic Type from there).
    static func metrics(_ style: Font.TextStyle) -> (size: CGFloat, weight: Font.Weight) {
        #if os(tvOS)
        switch style {
        case .largeTitle: return (76, .medium)
        case .title: return (76, .medium)
        case .title2: return (57, .medium)
        case .title3: return (48, .medium)
        case .headline: return (38, .medium)
        case .subheadline: return (29, .medium)
        case .body: return (29, .medium)
        case .callout: return (31, .medium)
        case .footnote: return (25, .regular)
        case .caption: return (25, .regular)
        case .caption2: return (23, .regular)
        default: return (29, .medium)
        }
        #else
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
        #endif
    }

    /// A UIKit font in Polarity Sans (or SF Pro when System font is chosen) that scales with Dynamic Type,
    /// optionally clamped to `maximumPointSize` so fixed-height bars never clip at AX Dynamic Type sizes.
    public static func uiFont(
        size: CGFloat,
        weight: UIFont.Weight,
        relativeTo style: UIFont.TextStyle = .body,
        maximumPointSize: CGFloat? = nil
    ) -> UIFont {
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                MainActorCache.resolvedUIFont(
                    size: size,
                    weight: weight,
                    relativeTo: style,
                    maximumPointSize: maximumPointSize
                )
            }
        }
        let category = UITraitCollection.current.preferredContentSizeCategory
        let sizeBits = Double(size).bitPattern
        let weightRawBits = Double(weight.rawValue).bitPattern
        let maxPointSizeBits = maximumPointSize.map { Double($0).bitPattern }
        let (family, cached): (PolarFontFamily, UIFont?) = lockedState.withLock { state in
            let fam = state.activeFamily
            let key = UIFontCacheKey(
                family: fam,
                sizeBits: sizeBits,
                weightRawBits: weightRawBits,
                style: style,
                maxPointSizeBits: maxPointSizeBits,
                category: category
            )
            return (fam, state.resolvedUIFonts[key])
        }
        if let cached { return cached }

        let base: UIFont
        if family == .system {
            base = .systemFont(ofSize: size, weight: weight)
        } else {
            let face = faceName(for: weight)
            base = (lockedIsFaceAvailable(face) ? UIFont(name: face, size: size) : nil)
                ?? .systemFont(ofSize: size, weight: weight)
        }
        let metricsObj = lockedMetrics(for: style)
        let scaled: UIFont
        if let maximumPointSize {
            scaled = metricsObj.scaledFont(for: base, maximumPointSize: maximumPointSize)
        } else {
            scaled = metricsObj.scaledFont(for: base)
        }
        let key = UIFontCacheKey(
            family: family,
            sizeBits: sizeBits,
            weightRawBits: weightRawBits,
            style: style,
            maxPointSizeBits: maxPointSizeBits,
            category: category
        )
        lockedState.withLock { state in
            if state.resolvedUIFonts.count >= fontCacheLimit {
                state.resolvedUIFonts.removeAll(keepingCapacity: true)
            }
            state.resolvedUIFonts[key] = scaled
        }
        return scaled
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

        let segmentNormalAttrs: [NSAttributedString.Key: Any] = [
            .font: uiFont(size: 13, weight: .medium, relativeTo: .subheadline, maximumPointSize: 17),
        ]
        let segmentSelectedAttrs: [NSAttributedString.Key: Any] = [
            .font: uiFont(size: 13, weight: .semibold, relativeTo: .subheadline, maximumPointSize: 17),
        ]
        let segment = UISegmentedControl.appearance()
        segment.setTitleTextAttributes(segmentNormalAttrs, for: .normal)
        segment.setTitleTextAttributes(segmentSelectedAttrs, for: .selected)

        let barButtonFont = uiFont(size: 17, weight: .regular, relativeTo: .body, maximumPointSize: 22)
        let barButtonAttrs: [NSAttributedString.Key: Any] = [.font: barButtonFont]
        UIBarButtonItem.appearance().setTitleTextAttributes(barButtonAttrs, for: .normal)
        UIBarButtonItem.appearance().setTitleTextAttributes(barButtonAttrs, for: .highlighted)

        refreshMountedUIKitControls(
            inlineAttrs: inlineAttrs,
            largeAttrs: largeAttrs,
            defaultScrollEdge: scrollEdge,
            segmentNormalAttrs: segmentNormalAttrs,
            segmentSelectedAttrs: segmentSelectedAttrs
        )
        #endif
    }

    #if os(iOS)
    /// Refreshes already-mounted `UINavigationBar` and `UISegmentedControl` instances across active
    /// windows so toggling `uiFont` updates visible UIKit chrome immediately without relaunch.
    @MainActor
    private static func refreshMountedUIKitControls(
        inlineAttrs: [NSAttributedString.Key: Any],
        largeAttrs: [NSAttributedString.Key: Any],
        defaultScrollEdge: UINavigationBarAppearance,
        segmentNormalAttrs: [NSAttributedString.Key: Any],
        segmentSelectedAttrs: [NSAttributedString.Key: Any]
    ) {
        let windows = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
        guard !windows.isEmpty else { return }

        var stack: [UIView] = windows
        while let view = stack.popLast() {
            if let navBar = view as? UINavigationBar {
                let updatedStandard = navBar.standardAppearance.copy()
                updatedStandard.titleTextAttributes = inlineAttrs
                updatedStandard.largeTitleTextAttributes = largeAttrs
                navBar.standardAppearance = updatedStandard

                if let existingScrollEdge = navBar.scrollEdgeAppearance {
                    let updatedScrollEdge = existingScrollEdge.copy()
                    updatedScrollEdge.titleTextAttributes = inlineAttrs
                    updatedScrollEdge.largeTitleTextAttributes = largeAttrs
                    navBar.scrollEdgeAppearance = updatedScrollEdge
                } else {
                    navBar.scrollEdgeAppearance = defaultScrollEdge
                }

                if let existingCompact = navBar.compactAppearance {
                    let updatedCompact = existingCompact.copy()
                    updatedCompact.titleTextAttributes = inlineAttrs
                    updatedCompact.largeTitleTextAttributes = largeAttrs
                    navBar.compactAppearance = updatedCompact
                }

                navBar.titleTextAttributes = inlineAttrs
                navBar.largeTitleTextAttributes = largeAttrs
                navBar.setNeedsLayout()
            } else if let segmented = view as? UISegmentedControl {
                segmented.setTitleTextAttributes(segmentNormalAttrs, for: .normal)
                segmented.setTitleTextAttributes(segmentSelectedAttrs, for: .selected)
                segmented.setNeedsLayout()
            }
            if !view.subviews.isEmpty {
                stack.append(contentsOf: view.subviews)
            }
        }
    }
    #endif
}

public extension Font {
    /// Polarity Sans at `size` (points at the default text size), scaling with Dynamic Type like `style`.
    /// Falls back cleanly to a `UIFontMetrics`-scaled system font preserving `weight` when System font is selected
    /// or when Polarity Sans is not registered in the current target (e.g. Xcode Previews).
    static func polar(
        _ size: CGFloat,
        weight: Font.Weight = .regular,
        relativeTo style: Font.TextStyle = .body
    ) -> Font {
        PolarFont.resolvedFont(size: size, weight: weight, relativeTo: style, family: nil, dynamicTypeSize: nil)
    }

    static func polar(
        _ size: CGFloat,
        weight: Font.Weight = .regular,
        relativeTo style: Font.TextStyle = .body,
        family: PolarFontFamily,
        dynamicTypeSize: DynamicTypeSize? = nil
    ) -> Font {
        PolarFont.resolvedFont(
            size: size,
            weight: weight,
            relativeTo: style,
            family: family,
            dynamicTypeSize: dynamicTypeSize
        )
    }

    /// Polarity Sans in a text style's size (and weight, unless one is given), scaling with Dynamic Type.
    static func polar(_ style: Font.TextStyle, weight: Font.Weight? = nil) -> Font {
        PolarFont.resolvedStyleFont(style: style, weight: weight, family: nil)
    }

    static func polar(_ style: Font.TextStyle, weight: Font.Weight? = nil, family: PolarFontFamily) -> Font {
        PolarFont.resolvedStyleFont(style: style, weight: weight, family: family)
    }

    /// Bundled OpenDyslexic typeface for accessible subtitle rendering and Settings previews.
    static func openDyslexic(_ size: CGFloat, bold: Bool = false, relativeTo style: Font.TextStyle = .body) -> Font {
        PolarFont.resolvedOpenDyslexicFont(size: size, bold: bold, relativeTo: style)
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
