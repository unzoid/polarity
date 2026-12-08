import Foundation
import PolarKit
import SwiftUI
import Testing

@Suite("Localization — PolarL10n, RTL, Typography & Settings", .serialized)
struct LocalizationTests {
    private func makeClient() throws -> (PolarClient, URL) {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-l10n-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let paths = ClientPaths(
            dataDir: dir.path,
            cacheDir: dir.appendingPathComponent("cache").path,
            downloadsDir: dir.appendingPathComponent("downloads").path
        )
        let client = try PolarClient(paths: paths, secrets: InMemoryKeychainStore(), events: nil)
        return (client, dir)
    }

    @Test("Supported language catalog defines exactly 25 languages with Arabic RTL and strictly excludes Hebrew")
    func supportedCatalogInvariants() {
        let supported = PolarInterfaceLanguage.supported
        #expect(supported.count == 25)

        let expectedCodes: [String] = [
            "en", "ar", "de", "es", "fr", "it", "pt-BR", "nl", "pl", "ru",
            "tr", "sv", "da", "nb", "fi", "cs", "uk", "id", "th", "vi",
            "ja", "ko", "zh-Hans", "zh-Hant", "hi",
        ]
        #expect(supported.map(\.code) == expectedCodes)
        #expect(Set(supported.map(\.code)).count == 25)

        // Strictly no Hebrew codes anywhere in supported metadata.
        for forbidden in ["he", "iw", "he-IL", "iw-IL"] {
            #expect(!PolarInterfaceLanguage.supportedCodes.contains(forbidden))
            #expect(PolarInterfaceLanguage.language(for: forbidden) == nil)
        }
        for lang in supported {
            #expect(!lang.nativeName.isEmpty)
            #expect(!lang.englishName.isEmpty)
            #expect(!lang.tmdbDefault.isEmpty)
            #expect(!lang.tmdbDefault.lowercased().hasPrefix("he"))
            #expect(!lang.tmdbDefault.lowercased().hasPrefix("iw"))
        }

        // Only Arabic is RTL.
        #expect(PolarInterfaceLanguage.rtlCodes == ["ar"])
        #expect(PolarInterfaceLanguage.language(for: "ar")?.isRTL == true)
        #expect(PolarInterfaceLanguage.language(for: "en")?.isRTL == false)
        #expect(PolarInterfaceLanguage.language(for: "pt-br")?.code == "pt-BR")
        #expect(PolarInterfaceLanguage.language(for: "zh-hans")?.tmdbDefault == "zh-CN")
        #expect(PolarInterfaceLanguage.language(for: "zh-hant")?.tmdbDefault == "zh-TW")
    }

    @Test("PolarL10n.resolveCode matches all 25 locales, variants, prefixes, system fallback, and never resolves Hebrew")
    func resolveCodeRules() {
        // Explicit exact codes
        for lang in PolarInterfaceLanguage.supported {
            #expect(PolarL10n.resolveCode(for: lang.code) == lang.code)
        }

        // Case-insensitive and underscore normalization
        #expect(PolarL10n.resolveCode(for: "pt-br") == "pt-BR")
        #expect(PolarL10n.resolveCode(for: "pt_BR") == "pt-BR")
        #expect(PolarL10n.resolveCode(for: "pt") == "pt-BR")
        #expect(PolarL10n.resolveCode(for: "pt-PT") == "pt-BR")

        // Chinese script / region mapping
        #expect(PolarL10n.resolveCode(for: "zh-Hans") == "zh-Hans")
        #expect(PolarL10n.resolveCode(for: "zh-CN") == "zh-Hans")
        #expect(PolarL10n.resolveCode(for: "zh-SG") == "zh-Hans")
        #expect(PolarL10n.resolveCode(for: "zh-Hans-CN") == "zh-Hans")
        #expect(PolarL10n.resolveCode(for: "zh") == "zh-Hans")
        #expect(PolarL10n.resolveCode(for: "zh-Hant") == "zh-Hant")
        #expect(PolarL10n.resolveCode(for: "zh-TW") == "zh-Hant")
        #expect(PolarL10n.resolveCode(for: "zh-HK") == "zh-Hant")
        #expect(PolarL10n.resolveCode(for: "zh-MO") == "zh-Hant")
        #expect(PolarL10n.resolveCode(for: "zh-Hant-TW") == "zh-Hant")

        // Norwegian mapping
        #expect(PolarL10n.resolveCode(for: "no") == "nb")
        #expect(PolarL10n.resolveCode(for: "no-NO") == "nb")
        #expect(PolarL10n.resolveCode(for: "nb-NO") == "nb")

        // Prefix matching
        #expect(PolarL10n.resolveCode(for: "es-MX") == "es")
        #expect(PolarL10n.resolveCode(for: "ar-SA") == "ar")
        #expect(PolarL10n.resolveCode(for: "ar-EG") == "ar")
        #expect(PolarL10n.resolveCode(for: "de-AT") == "de")
        #expect(PolarL10n.resolveCode(for: "fr-CA") == "fr")
        #expect(PolarL10n.resolveCode(for: "ja-JP") == "ja")
        #expect(PolarL10n.resolveCode(for: "en-GB") == "en")

        // Unknown & Hebrew strictly fall back to English
        #expect(PolarL10n.resolveCode(for: "he") == "en")
        #expect(PolarL10n.resolveCode(for: "he-IL") == "en")
        #expect(PolarL10n.resolveCode(for: "iw") == "en")
        #expect(PolarL10n.resolveCode(for: "iw-IL") == "en")
        #expect(PolarL10n.resolveCode(for: "xx-ZZ") == "en")

        // System default ("") inspects preferredLanguages in order, skipping Hebrew and unsupported codes
        #expect(PolarL10n.resolveCode(for: "", preferredLanguages: ["ja-JP", "en-US"]) == "ja")
        #expect(PolarL10n.resolveCode(for: "", preferredLanguages: ["he-IL"]) == "en")
        #expect(PolarL10n.resolveCode(for: "", preferredLanguages: ["iw-IL"]) == "en")
        #expect(PolarL10n.resolveCode(for: "", preferredLanguages: ["he-IL", "ar-SA"]) == "ar")
        #expect(PolarL10n.resolveCode(for: "", preferredLanguages: ["xx-XX", "zh-TW"]) == "zh-Hant")
        #expect(PolarL10n.resolveCode(for: "", preferredLanguages: []) == "en")
    }

    @Test("Instant runtime language switching updates locale, RTL layoutDirection, and Arabic tracking guard")
    @MainActor
    func instantRuntimeSwitchingAndArabicGuard() {
        let l10n = PolarL10n.shared
        let previousSetting = l10n.settingCode
        defer { l10n.apply(settingCode: previousSetting) }

        l10n.apply(settingCode: "en")
        #expect(l10n.settingCode == "en")
        #expect(l10n.activeCode == "en")
        #expect(l10n.locale.identifier == "en")
        #expect(l10n.layoutDirection == .leftToRight)
        #expect(l10n.isArabicScript == false)
        #expect(PolarL10n.isArabicScriptActive == false)
        #expect(PolarTextStyle.micro.tracking == 0.63)

        l10n.apply(settingCode: "ar")
        #expect(l10n.settingCode == "ar")
        #expect(l10n.activeCode == "ar")
        #expect(l10n.locale.identifier == "ar")
        #expect(l10n.layoutDirection == .rightToLeft)
        #expect(l10n.isArabicScript == true)
        #expect(PolarL10n.isArabicScriptActive == true)
        #expect(PolarL10n.isArabicLocale(l10n.locale) == true)
        #expect(PolarTextStyle.micro.tracking == 0)
        #expect(PolarTextStyle.micro.resolvedTracking(isArabicScript: true) == 0)
        #expect(PolarTextStyle.micro.resolvedTracking(isArabicScript: false) == 0.63)

        l10n.apply(settingCode: "ja")
        #expect(l10n.activeCode == "ja")
        #expect(l10n.layoutDirection == .leftToRight)
        #expect(l10n.isArabicScript == false)
        #expect(PolarTextStyle.micro.tracking == 0.63)

        l10n.apply(settingCode: "pt-BR")
        #expect(l10n.activeCode == "pt-BR")
        #expect(l10n.layoutDirection == .leftToRight)

        l10n.apply(settingCode: "", preferredLanguages: ["fr-FR"])
        #expect(l10n.settingCode == "")
        #expect(l10n.activeCode == "fr")
        #expect(l10n.layoutDirection == .leftToRight)

        // Hebrew setting safely falls back to English LTR
        l10n.apply(settingCode: "he")
        #expect(l10n.activeCode == "en")
        #expect(l10n.layoutDirection == .leftToRight)
        #expect(l10n.isArabicScript == false)
    }

    @Test("PolarSettingsDocument displayLanguage defaults to empty, decodes backward-compatibly, and stays separate from TMDB language")
    func settingsDocumentDisplayLanguageRoundTrip() throws {
        let defaults = PolarSettingsDocument()
        #expect(defaults.displayLanguage == "")
        #expect(defaults.language == "en-US")

        // Backward-compatible legacy JSON without displayLanguage
        let legacyJSON = #"{"language":"ja-JP","colorScheme":"light"}"#
        let fromLegacy = PolarSettingsDocument.from(jsonString: legacyJSON)
        #expect(fromLegacy.displayLanguage == "")
        #expect(fromLegacy.language == "ja-JP")

        let decodedLegacy = try JSONDecoder().decode(PolarSettingsDocument.self, from: Data(legacyJSON.utf8))
        #expect(decodedLegacy.displayLanguage == "")
        #expect(decodedLegacy.language == "ja-JP")

        let decodedEmpty = try JSONDecoder().decode(PolarSettingsDocument.self, from: Data("{}".utf8))
        #expect(decodedEmpty.displayLanguage == "")
        #expect(decodedEmpty.language == "en-US")

        // Round-trip via mergedJSON + from(jsonString:) keeping language separate
        var doc = PolarSettingsDocument()
        doc.displayLanguage = "ar"
        doc.language = "de-DE"
        let merged = try doc.mergedJSON(into: #"{"customDesktopOnlyKey":true}"#)
        let rawObj = try JSONSerialization.jsonObject(with: Data(merged.utf8)) as? [String: Any]
        #expect(rawObj?["displayLanguage"] as? String == "ar")
        #expect(rawObj?["language"] as? String == "de-DE")
        #expect(rawObj?["customDesktopOnlyKey"] as? Bool == true)

        let roundTripped = PolarSettingsDocument.from(jsonString: merged)
        #expect(roundTripped.displayLanguage == "ar")
        #expect(roundTripped.language == "de-DE")

        // Round-trip via Codable JSONEncoder / JSONDecoder
        doc.displayLanguage = "zh-Hans"
        doc.language = "en-US"
        let encoded = try JSONEncoder().encode(doc)
        let codableRoundTripped = try JSONDecoder().decode(PolarSettingsDocument.self, from: encoded)
        #expect(codableRoundTripped.displayLanguage == "zh-Hans")
        #expect(codableRoundTripped.language == "en-US")
    }

    @Test("AppModel.setDisplayLanguage persists through PolarClient and updates PolarL10n immediately")
    @MainActor
    func appModelPersistsDisplayLanguageThroughRustCore() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let previousSetting = PolarL10n.shared.settingCode
        defer { PolarL10n.shared.apply(settingCode: previousSetting) }

        let suiteName = "polarity.l10n.model.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let model = AppModel(client: client, defaults: defaults)
        #expect(model.settings.displayLanguage == "")

        model.setDisplayLanguage("ar")
        #expect(model.settings.displayLanguage == "ar")
        #expect(PolarL10n.shared.activeCode == "ar")
        #expect(PolarL10n.shared.layoutDirection == .rightToLeft)

        // Verify Rust core retained displayLanguage across reload into a fresh AppModel
        let persistedJSON = try client.settingsJson()
        let reparsed = PolarSettingsDocument.from(jsonString: persistedJSON)
        #expect(reparsed.displayLanguage == "ar")
        #expect(reparsed.language == "en-US")

        let reloaded = AppModel(client: client, defaults: defaults)
        reloaded.reloadLocalState()
        #expect(reloaded.settings.displayLanguage == "ar")
    }

    @Test("Compiled Localizable.xcstrings and L10n.generated.swift resolve plain, formatted, and plural strings from Bundle.module")
    @MainActor
    func bundleModuleXcstringsAndGeneratedL10nLookup() {
        let l10n = PolarL10n.shared
        let previousSetting = l10n.settingCode
        defer { l10n.apply(settingCode: previousSetting) }

        l10n.apply(settingCode: "en")
        #expect(l10n.hasBundleForActiveCode == true)
        #expect(L10n.Common.cancel == "Cancel")
        #expect(L10n.Common.save == "Save")
        #expect(L10n.Browse.becauseYouWatched(title: "Big Buck Bunny") == "Because you watched Big Buck Bunny")
        #expect(L10n.Media.episodes(count: 1) == "1 Episode")
        #expect(L10n.Media.episodes(count: 5) == "5 Episodes")
        #expect(L10n.Media.runtimeHoursMinutes(hours: 2, minutes: 15) == "2 hr 15 min")

        // Unknown key falls back cleanly to defaultValue, or key if defaultValue is empty
        #expect(PolarL10n.string("__missing.test.key__", defaultValue: "Fallback Copy") == "Fallback Copy")
        #expect(PolarL10n.string("__missing.test.key__") == "__missing.test.key__")

        // When switching to a locale without an .lproj yet, fallback to English keeps English plural grammar ("1 Episode")
        l10n.apply(settingCode: "ja")
        if !l10n.hasBundleForActiveCode {
            #expect(L10n.Media.episodes(count: 1) == "1 Episode")
            #expect(L10n.Media.episodes(count: 5) == "5 Episodes")
        }
    }

    @Test("Synthetic multi-.lproj bundle switches plain and .stringsdict plural rules instantaneously without restart")
    @MainActor
    func instantMultiLprojAndStringsdictSwitching() throws {
        let bundleDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("PolarMockL10n-\(UUID().uuidString).bundle", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: bundleDir) }

        let enDir = bundleDir.appendingPathComponent("en.lproj", isDirectory: true)
        let arDir = bundleDir.appendingPathComponent("ar.lproj", isDirectory: true)
        let jaDir = bundleDir.appendingPathComponent("ja.lproj", isDirectory: true)
        try FileManager.default.createDirectory(at: enDir, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: arDir, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: jaDir, withIntermediateDirectories: true)

        try "\"greeting\" = \"Hello\";\n\"only_in_en\" = \"English Only\";\n"
            .write(to: enDir.appendingPathComponent("Localizable.strings"), atomically: true, encoding: .utf8)
        try "\"greeting\" = \"مرحباً\";\n"
            .write(to: arDir.appendingPathComponent("Localizable.strings"), atomically: true, encoding: .utf8)
        try "\"greeting\" = \"こんにちは\";\n"
            .write(to: jaDir.appendingPathComponent("Localizable.strings"), atomically: true, encoding: .utf8)

        let arStringsdict = """
        <?xml version="1.0" encoding="UTF-8"?>
        <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
        <plist version="1.0">
        <dict>
            <key>episodes</key>
            <dict>
                <key>NSStringLocalizedFormatKey</key>
                <string>%#@count@</string>
                <key>count</key>
                <dict>
                    <key>NSStringFormatSpecTypeKey</key>
                    <string>NSStringPluralRuleType</string>
                    <key>NSStringFormatValueTypeKey</key>
                    <string>lld</string>
                    <key>zero</key>
                    <string>0 حلقات</string>
                    <key>one</key>
                    <string>حلقة واحدة</string>
                    <key>two</key>
                    <string>حلقتان</string>
                    <key>few</key>
                    <string>%lld حلقات</string>
                    <key>many</key>
                    <string>%lld حلقة</string>
                    <key>other</key>
                    <string>%lld حلقة</string>
                </dict>
            </dict>
        </dict>
        </plist>
        """
        try arStringsdict.write(
            to: arDir.appendingPathComponent("Localizable.stringsdict"),
            atomically: true,
            encoding: .utf8
        )

        let mockBundle = try #require(Bundle(url: bundleDir))
        let l10n = PolarL10n(settingCode: "en", bundle: mockBundle)
        #expect(l10n.string("greeting", defaultValue: "Fallback") == "Hello")
        #expect(l10n.string("only_in_en", defaultValue: "Fallback") == "English Only")

        // Switch instantly to Arabic: loads ar.lproj, evaluates Arabic CLDR plural rules, falls back missing keys to en.lproj
        l10n.apply(settingCode: "ar")
        #expect(l10n.hasBundleForActiveCode == true)
        #expect(l10n.string("greeting", defaultValue: "Fallback") == "مرحباً")
        #expect(l10n.string("only_in_en", defaultValue: "Fallback") == "English Only")
        #expect(l10n.format("episodes", defaultValue: "%1$lld Episodes", Int64(1)) == "حلقة واحدة")
        #expect(l10n.format("episodes", defaultValue: "%1$lld Episodes", Int64(2)) == "حلقتان")
        #expect(l10n.format("episodes", defaultValue: "%1$lld Episodes", Int64(5)).contains("حلقات"))

        // Switch instantly to Japanese
        l10n.apply(settingCode: "ja")
        #expect(l10n.hasBundleForActiveCode == true)
        #expect(l10n.string("greeting", defaultValue: "Fallback") == "こんにちは")
        #expect(l10n.string("only_in_en", defaultValue: "Fallback") == "English Only")
    }

    @Test("Locale-aware formatting helpers honor active runtime locale")
    @MainActor
    func localeAwareFormattingHelpers() {
        let l10n = PolarL10n(settingCode: "en")
        let refDate = Date(timeIntervalSince1970: 1_765_200_000) // Dec 2025
        let earlier = refDate.addingTimeInterval(-7200)

        #expect(l10n.formatNumber(12_345) == "12,345")
        #expect(l10n.formatNumber(8.76, maxFractionDigits: 1) == "8.8")
        #expect(!l10n.formatShortDate(refDate).isEmpty)
        #expect(!l10n.formatRelativeDate(earlier, relativeTo: refDate).isEmpty)
        #expect(l10n.formatDuration(5400).contains("1"))
        #expect(l10n.formatDuration(5400).contains("30"))
        #expect(l10n.formatDuration(45).contains("45"))
        #expect(l10n.languageDisplayName(for: "ja").lowercased().contains("japanese"))

        l10n.apply(settingCode: "de")
        #expect(l10n.formatNumber(12_345) == "12.345")
        #expect(l10n.formatNumber(8.76, maxFractionDigits: 1) == "8,8")
        #expect(l10n.languageDisplayName(for: "ja").lowercased().contains("japanisch"))
    }
}
