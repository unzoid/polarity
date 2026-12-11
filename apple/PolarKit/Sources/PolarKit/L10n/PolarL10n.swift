import Foundation
import Observation
import os
import SwiftUI

/// Descriptor for one of Polarity's 25 supported interface languages.
public struct PolarInterfaceLanguage: Identifiable, Hashable, Sendable {
    /// Canonical BCP 47 / Apple `.lproj` locale identifier (e.g. `"en"`, `"ar"`, `"pt-BR"`, `"zh-Hans"`).
    public let code: String
    /// Language name written in its own script (always readable regardless of current UI language).
    public let nativeName: String
    /// English display name for fallback, diagnostics, and search.
    public let englishName: String
    /// Whether this language renders right-to-left (`true` for Arabic).
    public let isRTL: Bool
    /// Default TMDB metadata locale paired with this interface language.
    public let tmdbDefault: String

    public var id: String { code }

    public init(
        code: String,
        nativeName: String,
        englishName: String,
        isRTL: Bool,
        tmdbDefault: String
    ) {
        self.code = code
        self.nativeName = nativeName
        self.englishName = englishName
        self.isRTL = isRTL
        self.tmdbDefault = tmdbDefault
    }

    /// All 25 supported interface languages.
    public static let supported: [PolarInterfaceLanguage] = [
        PolarInterfaceLanguage(code: "en", nativeName: "English", englishName: "English", isRTL: false, tmdbDefault: "en-US"),
        PolarInterfaceLanguage(code: "ar", nativeName: "العربية", englishName: "Arabic", isRTL: true, tmdbDefault: "ar-SA"),
        PolarInterfaceLanguage(code: "de", nativeName: "Deutsch", englishName: "German", isRTL: false, tmdbDefault: "de-DE"),
        PolarInterfaceLanguage(code: "es", nativeName: "Español", englishName: "Spanish", isRTL: false, tmdbDefault: "es-ES"),
        PolarInterfaceLanguage(code: "fr", nativeName: "Français", englishName: "French", isRTL: false, tmdbDefault: "fr-FR"),
        PolarInterfaceLanguage(code: "it", nativeName: "Italiano", englishName: "Italian", isRTL: false, tmdbDefault: "it-IT"),
        PolarInterfaceLanguage(code: "pt-BR", nativeName: "Português (Brasil)", englishName: "Portuguese (Brazil)", isRTL: false, tmdbDefault: "pt-BR"),
        PolarInterfaceLanguage(code: "nl", nativeName: "Nederlands", englishName: "Dutch", isRTL: false, tmdbDefault: "nl-NL"),
        PolarInterfaceLanguage(code: "pl", nativeName: "Polski", englishName: "Polish", isRTL: false, tmdbDefault: "pl-PL"),
        PolarInterfaceLanguage(code: "ru", nativeName: "Русский", englishName: "Russian", isRTL: false, tmdbDefault: "ru-RU"),
        PolarInterfaceLanguage(code: "tr", nativeName: "Türkçe", englishName: "Turkish", isRTL: false, tmdbDefault: "tr-TR"),
        PolarInterfaceLanguage(code: "sv", nativeName: "Svenska", englishName: "Swedish", isRTL: false, tmdbDefault: "sv-SE"),
        PolarInterfaceLanguage(code: "da", nativeName: "Dansk", englishName: "Danish", isRTL: false, tmdbDefault: "da-DK"),
        PolarInterfaceLanguage(code: "nb", nativeName: "Norsk (Bokmål)", englishName: "Norwegian Bokmål", isRTL: false, tmdbDefault: "nb-NO"),
        PolarInterfaceLanguage(code: "fi", nativeName: "Suomi", englishName: "Finnish", isRTL: false, tmdbDefault: "fi-FI"),
        PolarInterfaceLanguage(code: "cs", nativeName: "Čeština", englishName: "Czech", isRTL: false, tmdbDefault: "cs-CZ"),
        PolarInterfaceLanguage(code: "uk", nativeName: "Українська", englishName: "Ukrainian", isRTL: false, tmdbDefault: "uk-UA"),
        PolarInterfaceLanguage(code: "id", nativeName: "Bahasa Indonesia", englishName: "Indonesian", isRTL: false, tmdbDefault: "id-ID"),
        PolarInterfaceLanguage(code: "th", nativeName: "ไทย", englishName: "Thai", isRTL: false, tmdbDefault: "th-TH"),
        PolarInterfaceLanguage(code: "vi", nativeName: "Tiếng Việt", englishName: "Vietnamese", isRTL: false, tmdbDefault: "vi-VN"),
        PolarInterfaceLanguage(code: "ja", nativeName: "日本語", englishName: "Japanese", isRTL: false, tmdbDefault: "ja-JP"),
        PolarInterfaceLanguage(code: "ko", nativeName: "한국어", englishName: "Korean", isRTL: false, tmdbDefault: "ko-KR"),
        PolarInterfaceLanguage(code: "zh-Hans", nativeName: "中文（简体）", englishName: "Chinese (Simplified)", isRTL: false, tmdbDefault: "zh-CN"),
        PolarInterfaceLanguage(code: "zh-Hant", nativeName: "中文（繁體）", englishName: "Chinese (Traditional)", isRTL: false, tmdbDefault: "zh-TW"),
        PolarInterfaceLanguage(code: "hi", nativeName: "हिन्दी", englishName: "Hindi", isRTL: false, tmdbDefault: "hi-IN"),
    ]

    public static let supportedCodes: Set<String> = Set(supported.map(\.code))

    public static let rtlCodes: Set<String> = Set(supported.filter(\.isRTL).map(\.code))

    fileprivate static let canonicalByLowercase: [String: String] = Dictionary(
        uniqueKeysWithValues: supported.map { ($0.code.lowercased(), $0.code) }
    )

    private static let byCode: [String: PolarInterfaceLanguage] = Dictionary(
        uniqueKeysWithValues: supported.map { ($0.code, $0) }
    )

    public static func language(for code: String) -> PolarInterfaceLanguage? {
        if let exact = byCode[code] {
            return exact
        }
        if let canonical = canonicalByLowercase[code.lowercased()] {
            return byCode[canonical]
        }
        return nil
    }
}

/// Thread-safe runtime bundle & locale state backing `PolarL10n`, allowing lock-protected
/// `nonisolated` lookups from Swift 6 strict-concurrency code alongside lock-free `@MainActor`
/// fast paths and `@Observable` UI updates.
private final class PolarL10nRuntimeState: Sendable {
    struct Snapshot: Sendable {
        let settingCode: String
        let activeCode: String
        let locale: Locale
        let activeBundle: Bundle
        let englishBundle: Bundle
        let rootBundle: Bundle
        let activeBundleMatchesActiveCode: Bool
        let isArabicScript: Bool
    }

    private struct LockedState: Sendable {
        var lprojCache: [String: Bundle?]
        var snapshot: Snapshot
    }

    private let rootBundle: Bundle
    private let englishBundle: Bundle
    private let state: OSAllocatedUnfairLock<LockedState>

    init(rootBundle: Bundle, settingCode: String, preferredLanguages: [String]) {
        self.rootBundle = rootBundle
        let resolvedEn = Self.locateLprojBundle(for: "en", in: rootBundle)
        var initialCache: [String: Bundle?] = ["en": resolvedEn]
        let englishBundle = resolvedEn ?? rootBundle
        self.englishBundle = englishBundle

        let initialActive = PolarL10n.resolveCode(for: settingCode, preferredLanguages: preferredLanguages)
        let activeBundle: Bundle
        let activeBundleMatchesActiveCode: Bool
        if let cached = initialCache[initialActive] {
            activeBundle = cached ?? englishBundle
            activeBundleMatchesActiveCode = cached != nil
        } else {
            let located = Self.locateLprojBundle(for: initialActive, in: rootBundle)
            initialCache[initialActive] = located
            activeBundle = located ?? englishBundle
            activeBundleMatchesActiveCode = located != nil
        }

        let initialSnapshot = Snapshot(
            settingCode: settingCode,
            activeCode: initialActive,
            locale: Locale(identifier: initialActive),
            activeBundle: activeBundle,
            englishBundle: englishBundle,
            rootBundle: rootBundle,
            activeBundleMatchesActiveCode: activeBundleMatchesActiveCode,
            isArabicScript: initialActive == "ar"
        )
        self.state = OSAllocatedUnfairLock(
            initialState: LockedState(lprojCache: initialCache, snapshot: initialSnapshot)
        )
    }

    func update(settingCode: String, preferredLanguages: [String]) -> Snapshot {
        let nextActive = PolarL10n.resolveCode(for: settingCode, preferredLanguages: preferredLanguages)
        let root = rootBundle
        let english = englishBundle
        return state.withLock { locked in
            let located: Bundle?
            if let cached = locked.lprojCache[nextActive] {
                located = cached
            } else {
                let found = Self.locateLprojBundle(for: nextActive, in: root)
                locked.lprojCache[nextActive] = found
                located = found
            }

            let locale = locked.snapshot.activeCode == nextActive
                ? locked.snapshot.locale
                : Locale(identifier: nextActive)
            let nextSnapshot = Snapshot(
                settingCode: settingCode,
                activeCode: nextActive,
                locale: locale,
                activeBundle: located ?? english,
                englishBundle: english,
                rootBundle: root,
                activeBundleMatchesActiveCode: located != nil,
                isArabicScript: nextActive == "ar"
            )
            locked.snapshot = nextSnapshot
            return nextSnapshot
        }
    }

    func snapshot() -> Snapshot {
        state.withLock { $0.snapshot }
    }

    var isArabicScript: Bool {
        state.withLock { $0.snapshot.isArabicScript }
    }

    /// Resolves `<code >.lproj` inside `rootBundle` on both case-insensitive (macOS simulator)
    /// and case-sensitive (iOS / tvOS device) filesystems.
    private static func locateLprojBundle(for code: String, in rootBundle: Bundle) -> Bundle? {
        let underscore = code.replacingOccurrences(of: "-", with: "_")
        let candidates = [code, code.lowercased(), underscore, underscore.lowercased()]
        for candidate in candidates {
            if let path = rootBundle.path(forResource: candidate, ofType: "lproj"),
               let bundle = Bundle(path: path) {
                return bundle
            }
        }
        let targetNormalized = code.replacingOccurrences(of: "_", with: "-").lowercased()
        if let urls = rootBundle.urls(forResourcesWithExtension: "lproj", subdirectory: nil) {
            for url in urls {
                let name = url.deletingPathExtension().lastPathComponent
                    .replacingOccurrences(of: "_", with: "-")
                    .lowercased()
                if name == targetNormalized, let bundle = Bundle(url: url) {
                    return bundle
                }
            }
        }
        return nil
    }
}

/// Instant runtime localization engine for Polarity on iOS 17+ and tvOS 17+.
///
/// Switches `.lproj` resource bundles, `Locale`, and `LayoutDirection` per profile in real time
/// without restarting the process. SwiftUI views observing `PolarL10n.shared` (directly, via
/// `@Environment(\.polarL10n)`, or via generated `L10n.*` accessors) re-render immediately.
@MainActor
@Observable
public final class PolarL10n {
    private nonisolated static let sharedRuntimeState = PolarL10nRuntimeState(
        rootBundle: .module,
        settingCode: "",
        preferredLanguages: Locale.preferredLanguages
    )

    public static let shared = PolarL10n(runtimeState: sharedRuntimeState)

    private nonisolated static let missingSentinel = "\u{0000}__POLAR_L10N_MISSING__\u{0000}"
    private nonisolated static let englishLocale = Locale(identifier: "en")
    private static let resolvedFormatCacheLimit = 2048

    private struct ResolvedFormat: Sendable {
        let format: String
        let locale: Locale
    }

    private enum CachedFormatEntry {
        case found(ResolvedFormat)
        case missing
    }

    private enum DurationBucket: Hashable {
        case seconds
        case minutes
        case hoursMinutes
    }

    private struct DurationFormatterKey: Hashable {
        let localeIdentifier: String
        let bucket: DurationBucket
    }

    private static var relativeDateFormatters: [String: RelativeDateTimeFormatter] = [:]
    private static var durationFormatters: [DurationFormatterKey: DateComponentsFormatter] = [:]
    private static var shortDateStyles: [String: Date.FormatStyle] = [:]
    private static var integerFormatStyles: [String: IntegerFormatStyle<Int>] = [:]

    @ObservationIgnored
    private let runtimeState: PolarL10nRuntimeState

    @ObservationIgnored
    private var mainActorSnapshot: PolarL10nRuntimeState.Snapshot

    @ObservationIgnored
    private var resolvedFormatCache: [String: CachedFormatEntry] = [:]

    /// Raw persisted setting (`""` = follow system language, or a canonical language code).
    public private(set) var settingCode: String

    /// Resolved active language code from `PolarInterfaceLanguage.supported` (always one of the 25 codes).
    public private(set) var activeCode: String

    /// Active `Locale` matching `activeCode`.
    public var locale: Locale {
        _ = activeCode
        return mainActorSnapshot.locale
    }

    /// Active interface layout direction (`.rightToLeft` for Arabic, `.leftToRight` otherwise).
    public var layoutDirection: LayoutDirection {
        PolarInterfaceLanguage.rtlCodes.contains(activeCode) ? .rightToLeft : .leftToRight
    }

    /// Whether the active UI language uses Arabic cursive script (used to suppress letter tracking).
    public var isArabicScript: Bool {
        activeCode == "ar"
    }

    /// Descriptor for the currently active language.
    public var activeLanguage: PolarInterfaceLanguage {
        PolarInterfaceLanguage.language(for: activeCode) ?? PolarInterfaceLanguage.supported[0]
    }

    /// Whether `Bundle.module` (or the injected root bundle) contains a dedicated `.lproj` for `activeCode`.
    public var hasBundleForActiveCode: Bool {
        _ = activeCode
        return mainActorSnapshot.activeBundleMatchesActiveCode
    }

    public init(
        settingCode: String = "",
        preferredLanguages: [String] = Locale.preferredLanguages,
        bundle: Bundle? = nil
    ) {
        let state = PolarL10nRuntimeState(
            rootBundle: bundle ?? .module,
            settingCode: settingCode,
            preferredLanguages: preferredLanguages
        )
        let snap = state.snapshot()
        self.runtimeState = state
        self.mainActorSnapshot = snap
        self.settingCode = snap.settingCode
        self.activeCode = snap.activeCode
    }

    private init(runtimeState: PolarL10nRuntimeState) {
        let snap = runtimeState.snapshot()
        self.runtimeState = runtimeState
        self.mainActorSnapshot = snap
        self.settingCode = snap.settingCode
        self.activeCode = snap.activeCode
    }

    /// Thread-safe check for whether the shared runtime locale is currently Arabic cursive script.
    /// Registers an `@Observable` dependency when evaluated on the main thread with zero locking.
    public nonisolated static var isArabicScriptActive: Bool {
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                shared.activeCode == "ar"
            }
        }
        return sharedRuntimeState.isArabicScript
    }

    /// Returns `true` when `locale` represents an Arabic script locale (`ar`, `ar-SA`, etc.).
    public nonisolated static func isArabicLocale(_ locale: Locale) -> Bool {
        if let code = locale.language.languageCode?.identifier, !code.isEmpty {
            return code.caseInsensitiveCompare("ar") == .orderedSame
        }
        let utf8 = locale.identifier.utf8
        guard utf8.count >= 2 else { return false }
        let i0 = utf8.startIndex
        let i1 = utf8.index(after: i0)
        let c0 = utf8[i0] | 0x20
        let c1 = utf8[i1] | 0x20
        guard c0 == UInt8(ascii: "a") && c1 == UInt8(ascii: "r") else { return false }
        if utf8.count == 2 { return true }
        let c2 = utf8[utf8.index(after: i1)]
        return c2 == UInt8(ascii: "-") || c2 == UInt8(ascii: "_")
    }

    /// Resolves a persisted `displayLanguage` setting (`""` = System default, or an explicit tag)
    /// into one of Polarity's 25 supported interface language codes (falling back to `"en"`).
    public nonisolated static func resolveCode(
        for setting: String,
        preferredLanguages: [String] = Locale.preferredLanguages
    ) -> String {
        let trimmed = setting.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty {
            return matchSupportedTag(trimmed) ?? "en"
        }
        for tag in preferredLanguages {
            if let matched = matchSupportedTag(tag) {
                return matched
            }
        }
        return "en"
    }

    /// Instance forwarding convenience for `PolarL10n.resolveCode(for:preferredLanguages:)`.
    public nonisolated func resolveCode(
        for setting: String,
        preferredLanguages: [String] = Locale.preferredLanguages
    ) -> String {
        Self.resolveCode(for: setting, preferredLanguages: preferredLanguages)
    }

    private nonisolated static func matchSupportedTag(_ rawTag: String) -> String? {
        let normalized = rawTag
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "_", with: "-")
        guard !normalized.isEmpty else { return nil }

        let parts = normalized.split(separator: "-").map { $0.lowercased() }
        guard let primary = parts.first, !primary.isEmpty else { return nil }

        // Excluded language codes always fall through so they never resolve.
        if primary == "he" || primary == "iw" {
            return nil
        }

        if let exact = PolarInterfaceLanguage.canonicalByLowercase[normalized.lowercased()] {
            return exact
        }

        switch primary {
        case "zh":
            let rest = Set(parts.dropFirst())
            if rest.contains("hant") || !rest.isDisjoint(with: ["tw", "hk", "mo"]) {
                return "zh-Hant"
            }
            if rest.contains("hans") || !rest.isDisjoint(with: ["cn", "sg", "my"]) {
                return "zh-Hans"
            }
            return "zh-Hans"
        case "pt":
            return "pt-BR"
        case "nb", "no":
            return "nb"
        case "in":
            return "id"
        default:
            if let matched = PolarInterfaceLanguage.canonicalByLowercase[primary] {
                return matched
            }
            return nil
        }
    }

    /// Applies a new persisted language setting immediately, updating cached `.lproj` lookup state
    /// and triggering reactive SwiftUI updates without restarting the app.
    public func apply(settingCode: String) {
        apply(settingCode: settingCode, preferredLanguages: Locale.preferredLanguages)
    }

    /// Applies a new language setting using an explicit `preferredLanguages` list (useful for testing).
    public func apply(settingCode: String, preferredLanguages: [String]) {
        let snap = runtimeState.update(settingCode: settingCode, preferredLanguages: preferredLanguages)
        let bundleChanged = self.activeCode != snap.activeCode
            || self.mainActorSnapshot.activeBundle !== snap.activeBundle
            || self.mainActorSnapshot.activeBundleMatchesActiveCode != snap.activeBundleMatchesActiveCode
        self.mainActorSnapshot = snap
        if bundleChanged {
            resolvedFormatCache.removeAll(keepingCapacity: true)
        }
        if self.settingCode != snap.settingCode {
            self.settingCode = snap.settingCode
        }
        if self.activeCode != snap.activeCode {
            self.activeCode = snap.activeCode
        }
    }

    // MARK: - Runtime String & Format Lookup (Shared Static + Instance)

    /// Looks up a plain localized string from the active `.lproj` bundle on `PolarL10n.shared`.
    public nonisolated static func string(_ key: String, defaultValue: String = "") -> String {
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                shared.lookupRawFormatOnMainActor(forKey: key, defaultValue: defaultValue).format
            }
        }
        return lookupRawFormat(in: sharedRuntimeState, forKey: key, defaultValue: defaultValue).format
    }

    /// Looks up and formats a localized string (including `.stringsdict` plural rules) on `PolarL10n.shared`.
    public nonisolated static func format(_ key: String, defaultValue: String = "", arguments: [CVarArg]) -> String {
        let resolved: ResolvedFormat
        if Thread.isMainThread {
            resolved = MainActor.assumeIsolated {
                shared.lookupRawFormatOnMainActor(forKey: key, defaultValue: defaultValue)
            }
        } else {
            resolved = lookupRawFormat(in: sharedRuntimeState, forKey: key, defaultValue: defaultValue)
        }
        return String(format: resolved.format, locale: resolved.locale, arguments: arguments)
    }

    /// Looks up and formats a localized string (including `.stringsdict` plural rules) on `PolarL10n.shared`.
    public nonisolated static func format(_ key: String, defaultValue: String = "", _ args: CVarArg...) -> String {
        format(key, defaultValue: defaultValue, arguments: args)
    }

    /// Looks up a plain localized string in the active `.lproj` sub-bundle, falling back to
    /// `en.lproj`, `Bundle.module`, `defaultValue`, and finally `key`.
    public nonisolated func string(_ key: String, defaultValue: String = "") -> String {
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                self.lookupRawFormatOnMainActor(forKey: key, defaultValue: defaultValue).format
            }
        }
        return Self.lookupRawFormat(in: runtimeState, forKey: key, defaultValue: defaultValue).format
    }

    /// Looks up a localized format template (including `.stringsdict` plural dictionaries) and
    /// formats it with the active runtime `Locale`.
    public nonisolated func format(_ key: String, defaultValue: String = "", arguments: [CVarArg]) -> String {
        let resolved: ResolvedFormat
        if Thread.isMainThread {
            resolved = MainActor.assumeIsolated {
                self.lookupRawFormatOnMainActor(forKey: key, defaultValue: defaultValue)
            }
        } else {
            resolved = Self.lookupRawFormat(in: runtimeState, forKey: key, defaultValue: defaultValue)
        }
        return String(format: resolved.format, locale: resolved.locale, arguments: arguments)
    }

    /// Variadic convenience overload for `format(_:defaultValue:arguments:)`.
    public nonisolated func format(_ key: String, defaultValue: String = "", _ args: CVarArg...) -> String {
        format(key, defaultValue: defaultValue, arguments: args)
    }

    private func lookupRawFormatOnMainActor(forKey key: String, defaultValue: String) -> ResolvedFormat {
        _ = activeCode
        if let cached = resolvedFormatCache[key] {
            switch cached {
            case let .found(resolved):
                return resolved
            case .missing:
                return ResolvedFormat(
                    format: defaultValue.isEmpty ? key : defaultValue,
                    locale: Self.englishLocale
                )
            }
        }
        if let resolved = Self.resolveRawFormat(in: mainActorSnapshot, forKey: key) {
            if resolvedFormatCache.count >= Self.resolvedFormatCacheLimit {
                resolvedFormatCache.removeAll(keepingCapacity: true)
            }
            resolvedFormatCache[key] = .found(resolved)
            return resolved
        }
        if resolvedFormatCache.count >= Self.resolvedFormatCacheLimit {
            resolvedFormatCache.removeAll(keepingCapacity: true)
        }
        resolvedFormatCache[key] = .missing
        return ResolvedFormat(
            format: defaultValue.isEmpty ? key : defaultValue,
            locale: Self.englishLocale
        )
    }

    private nonisolated static func lookupRawFormat(
        in state: PolarL10nRuntimeState,
        forKey key: String,
        defaultValue: String
    ) -> ResolvedFormat {
        let snap = state.snapshot()
        if let resolved = resolveRawFormat(in: snap, forKey: key) {
            return resolved
        }
        return ResolvedFormat(
            format: defaultValue.isEmpty ? key : defaultValue,
            locale: englishLocale
        )
    }

    private nonisolated static func resolveRawFormat(
        in snap: PolarL10nRuntimeState.Snapshot,
        forKey key: String
    ) -> ResolvedFormat? {
        let candidate = snap.activeBundle.localizedString(forKey: key, value: missingSentinel, table: nil)
        if candidate != missingSentinel {
            let effectiveLocale = snap.activeBundleMatchesActiveCode ? snap.locale : englishLocale
            return ResolvedFormat(format: candidate, locale: effectiveLocale)
        }

        if snap.activeBundle !== snap.englishBundle {
            let fallback = snap.englishBundle.localizedString(forKey: key, value: missingSentinel, table: nil)
            if fallback != missingSentinel {
                return ResolvedFormat(format: fallback, locale: englishLocale)
            }
        }

        if snap.activeBundle !== snap.rootBundle && snap.englishBundle !== snap.rootBundle {
            let rootFallback = snap.rootBundle.localizedString(forKey: key, value: missingSentinel, table: nil)
            if rootFallback != missingSentinel {
                return ResolvedFormat(format: rootFallback, locale: englishLocale)
            }
        }

        return nil
    }

    // MARK: - Locale-Aware Formatting Helpers

    /// Formats an integer according to the active runtime `locale`.
    public func formatNumber(_ value: Int) -> String {
        let code = activeCode
        let style: IntegerFormatStyle<Int>
        if let cached = Self.integerFormatStyles[code] {
            style = cached
        } else {
            let created = IntegerFormatStyle<Int>.number.locale(mainActorSnapshot.locale)
            Self.integerFormatStyles[code] = created
            style = created
        }
        return value.formatted(style)
    }

    /// Formats a floating-point number according to the active runtime `locale`.
    public func formatNumber(_ value: Double, maxFractionDigits: Int = 1) -> String {
        let clamped = max(0, maxFractionDigits)
        return value.formatted(
            .number
                .precision(.fractionLength(0 ... clamped))
                .locale(locale)
        )
    }

    /// Formats a date in abbreviated form (e.g. `Dec 8, 2026` in `en`) using the active runtime `locale`.
    public func formatShortDate(_ date: Date) -> String {
        let code = activeCode
        let style: Date.FormatStyle
        if let cached = Self.shortDateStyles[code] {
            style = cached
        } else {
            let created = Date.FormatStyle(date: .abbreviated, time: .omitted, locale: mainActorSnapshot.locale)
            Self.shortDateStyles[code] = created
            style = created
        }
        return date.formatted(style)
    }

    /// Formats a relative timestamp (e.g. `2 hr. ago`, `in 3 days`) using the active runtime `locale`.
    public func formatRelativeDate(_ date: Date, relativeTo reference: Date = Date()) -> String {
        let code = activeCode
        let formatter: RelativeDateTimeFormatter
        if let cached = Self.relativeDateFormatters[code] {
            formatter = cached
        } else {
            let created = RelativeDateTimeFormatter()
            created.locale = mainActorSnapshot.locale
            created.unitsStyle = .short
            Self.relativeDateFormatters[code] = created
            formatter = created
        }
        return formatter.localizedString(for: date, relativeTo: reference)
    }

    /// Formats a media duration in seconds (e.g. `1h 30m`, `42m`, `15s`) using the active runtime `locale`.
    public func formatDuration(_ seconds: TimeInterval) -> String {
        let clamped = max(0, seconds)
        let bucket: DurationBucket = if clamped < 60 {
            .seconds
        } else if clamped < 3600 {
            .minutes
        } else {
            .hoursMinutes
        }
        let code = activeCode
        let key = DurationFormatterKey(localeIdentifier: code, bucket: bucket)
        let formatter: DateComponentsFormatter
        if let cached = Self.durationFormatters[key] {
            formatter = cached
        } else {
            let created = DateComponentsFormatter()
            var calendar = Calendar(identifier: .gregorian)
            calendar.locale = mainActorSnapshot.locale
            created.calendar = calendar
            created.unitsStyle = .abbreviated
            created.zeroFormattingBehavior = .dropLeading
            switch bucket {
            case .seconds:
                created.allowedUnits = [.second]
            case .minutes:
                created.allowedUnits = [.minute]
            case .hoursMinutes:
                created.allowedUnits = [.hour, .minute]
            }
            Self.durationFormatters[key] = created
            formatter = created
        }
        return formatter.string(from: clamped) ?? "\(Int(clamped))s"
    }

    /// Returns the localized display name of a language/locale code in the active runtime `locale`.
    public func languageDisplayName(for code: String) -> String {
        let trimmed = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return "" }
        if let localized = locale.localizedString(forIdentifier: trimmed), !localized.isEmpty {
            return localized
        }
        if let localized = locale.localizedString(forLanguageCode: trimmed), !localized.isEmpty {
            return localized
        }
        if let known = PolarInterfaceLanguage.language(for: trimmed) {
            return known.nativeName
        }
        return trimmed
    }
}

private struct PolarL10nKey: EnvironmentKey {
    static let defaultValue: PolarL10n? = nil
}

public extension EnvironmentValues {
    /// Active runtime localization controller (`PolarL10n.shared` by default).
    var polarL10n: PolarL10n {
        get {
            if let existing = self[PolarL10nKey.self] {
                return existing
            }
            return MainActor.assumeIsolated { PolarL10n.shared }
        }
        set { self[PolarL10nKey.self] = newValue }
    }
}
