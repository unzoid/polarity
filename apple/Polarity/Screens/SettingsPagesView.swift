import GameController
import PolarFFI
import PolarKit
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// MARK: - Languages

/// The languages the settings offer, as ISO 639-1 codes the other apps also save (`PREFERRED_LANGUAGES`).
enum SettingsLanguages {
    static let preferred = [
        "en", "es", "fr", "de", "it", "pt", "pt-BR", "nl", "sv", "da", "no", "fi", "pl", "cs", "sk", "hu", "ro", "bg",
        "hr", "sr", "sl", "el", "tr", "ru", "uk", "ar", "fa", "hi", "th", "vi", "id", "ms", "ja", "ko", "zh",
    ]

    /// TMDB metadata locales (`METADATA_LANGUAGES` in `src/lib/settings/schema.ts`).
    static let metadataLocales = [
        "en-US", "en-GB", "es-ES", "es-MX", "fr-FR", "de-DE", "it-IT", "pt-PT", "pt-BR", "nl-NL", "sv-SE", "da-DK", "nb-NO",
        "fi-FI", "pl-PL", "cs-CZ", "hu-HU", "ro-RO", "el-GR", "tr-TR", "ru-RU", "uk-UA", "ar-SA", "hi-IN", "th-TH",
        "vi-VN", "id-ID", "ja-JP", "ko-KR", "zh-CN", "zh-TW",
    ]

    private static func isExcludedCode(_ code: String) -> Bool {
        let primary = code
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "_", with: "-")
            .split(separator: "-")
            .first?
            .lowercased()
        return primary == "he" || primary == "iw"
    }

    @MainActor
    static func name(_ code: String) -> String {
        let localized = PolarL10n.shared.languageDisplayName(for: code)
        guard !localized.isEmpty else { return code }
        return localized.capitalized(with: PolarL10n.shared.locale)
    }

    /// "Default"/"Off" first, then the languages (and the saved one, if it isn't listed).
    @MainActor
    static func choices(current: String, none: String) -> [(String, String)] {
        let own = (current == "same" || current == "original" || isExcludedCode(current)) ? "" : current
        let codes = !own.isEmpty && !preferred.contains(own) ? [own] + preferred : preferred
        return [("", none)] + codes.map { ($0, name($0)) }
    }

    @MainActor
    static func metadataChoices(current: String) -> [(String, String)] {
        let own = isExcludedCode(current) ? "" : current
        let codes = !own.isEmpty && !metadataLocales.contains(own) ? [own] + metadataLocales : metadataLocales
        return codes.map { ($0, name($0)) }
    }
}

// MARK: - Raw Rust Settings Helpers

/// Safe reader for `tmdbModules` in Rust `crates/app/src/store.rs::Settings`.
/// Mutations go through `AppModel.patchRawSettingsObjectAsync(_:)` on `ffiQueue`.
@MainActor
enum SettingsRawStore {
    static func rawDictionary(from model: AppModel) -> [String: Any] {
        guard let json = try? model.client?.settingsJson(),
              let data = json.data(using: .utf8),
              let dict = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return [:]
        }
        return dict
    }

    static func tmdbModules(from model: AppModel) -> [String: Bool] {
        rawDictionary(from: model)["tmdbModules"] as? [String: Bool] ?? [:]
    }
}

/// Single-line Settings menu picker row preventing SwiftUI's automatic `Picker`
/// from wrapping longer option labels onto a left-indented second line on iPhone widths.
struct SettingsMenuPickerRow<SelectionValue: Hashable, RowLabel: View, MenuContent: View>: View {
    let selection: Binding<SelectionValue>
    let selectedTitle: String
    let valueColor: Color
    @ViewBuilder let rowLabel: () -> RowLabel
    @ViewBuilder let menuContent: () -> MenuContent

    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    init(
        selection: Binding<SelectionValue>,
        selectedTitle: String,
        valueColor: Color = PolarColors.ink,
        @ViewBuilder label: @escaping () -> RowLabel,
        @ViewBuilder content: @escaping () -> MenuContent
    ) {
        self.selection = selection
        self.selectedTitle = selectedTitle
        self.valueColor = valueColor
        self.rowLabel = label
        self.menuContent = content
    }

    var body: some View {
        Menu {
            Picker(selection: selection) {
                menuContent()
            } label: {
                EmptyView()
            }
        } label: {
            if dynamicTypeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 4) {
                    rowLabel()
                    valueLabel
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            } else {
                HStack(spacing: 8) {
                    rowLabel()
                        .lineLimit(1)
                        .minimumScaleFactor(0.88)
                        .allowsTightening(true)
                        .layoutPriority(1)
                    Spacer(minLength: 6)
                    valueLabel
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
        }
        .accessibilityValue(selectedTitle)
    }

    private var valueLabel: some View {
        HStack(spacing: 4) {
            Text(selectedTitle)
                .font(.polar(.body))
                .lineLimit(1)
                .minimumScaleFactor(0.82)
                .allowsTightening(true)
                .truncationMode(.tail)
            Image(systemName: "chevron.up.chevron.down")
                .font(.polar(11, weight: .semibold, relativeTo: .caption2))
                .accessibilityHidden(true)
        }
        .foregroundStyle(valueColor)
        .accessibilityHidden(true)
    }
}

struct SettingsMenuPickerTitleLabel: View {
    let title: String

    var body: some View {
        Text(title)
            .font(.polar(.body))
            .foregroundStyle(PolarColors.ink)
    }
}

extension SettingsMenuPickerRow where RowLabel == SettingsMenuPickerTitleLabel {
    init(
        _ title: String,
        selection: Binding<SelectionValue>,
        selectedTitle: String,
        valueColor: Color = PolarColors.ink,
        @ViewBuilder content: @escaping () -> MenuContent
    ) {
        self.init(
            selection: selection,
            selectedTitle: selectedTitle,
            valueColor: valueColor,
            label: { SettingsMenuPickerTitleLabel(title: title) },
            content: content
        )
    }
}

// MARK: - Playback Settings

struct PlaybackSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n
    @State private var draft = PolarSettingsDocument()

    private let seekSteps = [5, 10, 15, 30]
    private let speeds: [Double] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0]

    private var nextUpTimingTitle: String {
        switch draft.nextUpTiming {
        case "end": PolarL10n.string("apple_settings.nextUpAtTheEnd", defaultValue: "At the End")
        default: PolarL10n.string("apple_settings.nextUpWhenCreditsStart", defaultValue: "When Credits Start")
        }
    }

    private func seekStepTitle(_ step: Int) -> String {
        PolarL10n.format(
            "apple_settings.secondsCount",
            defaultValue: step == 1 ? "%1$lld second" : "%1$lld seconds",
            Int64(step)
        )
    }

    private var timeDisplayTitle: String {
        switch draft.timeDisplay {
        case "elapsed": PolarL10n.string("apple_settings.timeDisplayElapsed", defaultValue: "Elapsed / Total")
        case "endsAt": PolarL10n.string("apple_settings.timeDisplayEndsAt", defaultValue: "Ends At")
        default: PolarL10n.string("apple_settings.timeDisplayRemaining", defaultValue: "Time Left")
        }
    }

    private func speedTitle(_ speed: Double) -> String {
        speed == 1.0
            ? PolarL10n.string("apple_settings.speedNormal", defaultValue: "1× (Normal)")
            : PolarL10n.format(
                "apple_settings.speedMultiplier",
                defaultValue: "%1$@×",
                PolarL10n.shared.formatNumber(speed, maxFractionDigits: 2)
            )
    }

    var body: some View {
        List {
            Section {
                Toggle(PolarL10n.string("apple_settings.autoplayNextEpisode", defaultValue: "Autoplay Next Episode"), isOn: binding(\.autoplayNext))
                    .tint(accent)
                if draft.autoplayNext {
                    Stepper(value: binding(\.autoplayCountdown), in: 3...60) {
                        Text(
                            PolarL10n.format(
                                "apple_settings.countdownSeconds",
                                defaultValue: "Countdown: %1$llds",
                                Int64(draft.autoplayCountdown)
                            )
                        )
                        .monospacedDigit()
                    }
                    Stepper(value: binding(\.stillWatchingAfter), in: 0...12) {
                        Text(
                            draft.stillWatchingAfter == 0
                                ? PolarL10n.string("apple_settings.stillWatchingNever", defaultValue: "Still Watching: Never")
                                : PolarL10n.format(
                                    "apple_settings.stillWatchingAfterEpisodes",
                                    defaultValue: "Still Watching: After %1$lld ep.",
                                    Int64(draft.stillWatchingAfter)
                                )
                        )
                        .monospacedDigit()
                    }
                }
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.nextUpPromptLabel", defaultValue: "Next Up Prompt"),
                    selection: binding(\.nextUpTiming),
                    selectedTitle: nextUpTimingTitle
                ) {
                    Text(PolarL10n.string("apple_settings.nextUpWhenCreditsStart", defaultValue: "When Credits Start")).tag("credits")
                    Text(PolarL10n.string("apple_settings.nextUpAtTheEnd", defaultValue: "At the End")).tag("end")
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.upNextAutoplayHeader", defaultValue: "Up next & autoplay"))
            }
            .polarGroupedRow()

            Section {
                Toggle(PolarL10n.string("apple_settings.autoSkipIntros", defaultValue: "Auto-Skip Intros"), isOn: binding(\.autoSkip))
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.autoSkipRecaps", defaultValue: "Auto-Skip Recaps"), isOn: binding(\.autoSkipRecaps))
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.resumeWhereLeftOff", defaultValue: "Resume Where I Left Off"), isOn: binding(\.resumePlayback))
                    .tint(accent)
                if draft.resumePlayback {
                    Stepper(value: binding(\.resumeRewind), in: 0...60, step: 5) {
                        Text(
                            draft.resumeRewind == 0
                                ? PolarL10n.string("apple_settings.resumeRewindOff", defaultValue: "Back Up When Resuming: Off")
                                : PolarL10n.format(
                                    "apple_settings.resumeRewindSeconds",
                                    defaultValue: "Back Up When Resuming: %1$llds",
                                    Int64(draft.resumeRewind)
                                )
                        )
                            .monospacedDigit()
                    }
                }
                Stepper(value: binding(\.watchedThreshold), in: 50...100, step: 2) {
                    Text(
                        PolarL10n.format(
                            "apple_settings.markWatchedAtPercent",
                            defaultValue: "Mark Watched at %1$lld%%",
                            Int64(draft.watchedThreshold)
                        )
                    )
                    .monospacedDigit()
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.skipResumeHeader", defaultValue: "Skip & resume"))
            }
            .polarGroupedRow()

            Section {
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.doubleTapSeekLabel", defaultValue: "Double-Tap Seek"),
                    selection: binding(\.seekStep),
                    selectedTitle: seekStepTitle(draft.seekStep)
                ) {
                    ForEach(seekSteps, id: \.self) { step in
                        Text(seekStepTitle(step))
                            .tag(step)
                    }
                }
                Stepper(value: binding(\.controlsHideSecs), in: 1...15) {
                    Text(
                        PolarL10n.format(
                            "apple_settings.autoHideControlsSeconds",
                            defaultValue: "Auto-Hide Controls: %1$llds",
                            Int64(draft.controlsHideSecs)
                        )
                    )
                    .monospacedDigit()
                }
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.timeDisplayLabel", defaultValue: "Time Display"),
                    selection: binding(\.timeDisplay),
                    selectedTitle: timeDisplayTitle
                ) {
                    Text(PolarL10n.string("apple_settings.timeDisplayRemaining", defaultValue: "Time Left")).tag("remaining")
                    Text(PolarL10n.string("apple_settings.timeDisplayElapsed", defaultValue: "Elapsed / Total")).tag("elapsed")
                    Text(PolarL10n.string("apple_settings.timeDisplayEndsAt", defaultValue: "Ends At")).tag("endsAt")
                }
                Toggle(PolarL10n.string("apple_settings.timelineScrubPreviews", defaultValue: "Timeline Scrub Previews"), isOn: binding(\.seekPreviews))
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.rememberPlaybackSpeed", defaultValue: "Remember Playback Speed"), isOn: Binding(
                    get: { draft.rememberSpeed },
                    set: { remember in
                        draft.rememberSpeed = remember
                        if !remember {
                            draft.playbackSpeed = 1.0
                        }
                        model.saveSettings(draft)
                    }
                ))
                .tint(accent)
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.defaultSpeedLabel", defaultValue: "Default Speed"),
                    selection: binding(\.playbackSpeed),
                    selectedTitle: speedTitle(draft.playbackSpeed)
                ) {
                    ForEach(speeds, id: \.self) { sp in
                        Text(speedTitle(sp))
                            .tag(sp)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.playerControlsSpeedHeader", defaultValue: "Player controls & speed"))
            }
            .polarGroupedRow()
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(L10n.Settings.Section.playback)
        .scrollDismissesKeyboard(.interactively)
        .onAppear { draft = model.settings }
        .onChange(of: model.settings) { _, updated in draft = updated }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Subtitles & Audio Settings

struct SubtitlesSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n
    @State private var draft = PolarSettingsDocument()
    @State private var isSyncingTune = false

    // Device-local subtitle timing & libmpv sound preferences
    @AppStorage("polarity.prefs.subtitleDelay") private var defaultDelay: Double = 0.0
    @AppStorage("polarity.prefs.dialogueBoost") private var dialogueBoost: Bool = false
    @AppStorage("polarity.prefs.volumeLeveling") private var volumeLeveling: Bool = false
    @AppStorage("polarity.prefs.drcProfile") private var drcProfile: String = "livingRoom"

    private var fonts: [(String, String)] {
        SubtitleStyleOptions.fonts(current: draft.subtitleFont).map { font, label in
            (font, label == "Default" ? L10n.Common.default : label)
        }
    }
    private let colors = SubtitleStyleOptions.colors
    private let outlineColors = SubtitleStyleOptions.outlineColors

    /// Audio's list: Default, Original language, then the languages.
    private var audioChoices: [(String, String)] {
        let all = SettingsLanguages.choices(current: draft.audioLanguage, none: L10n.Common.default)
        return [
            all[0],
            ("original", PolarL10n.string("apple_settings.originalLanguage", defaultValue: "Original Language")),
        ] + all.dropFirst()
    }

    private func localizedColorName(_ englishName: String) -> String {
        switch englishName {
        case "White": PolarL10n.string("apple_settings.colorWhite", defaultValue: "White")
        case "Yellow": PolarL10n.string("apple_settings.colorYellow", defaultValue: "Yellow")
        case "Cyan": PolarL10n.string("apple_settings.colorCyan", defaultValue: "Cyan")
        case "Green": PolarL10n.string("apple_settings.colorGreen", defaultValue: "Green")
        case "Pink": PolarL10n.string("apple_settings.colorPink", defaultValue: "Pink")
        case "Black": PolarL10n.string("apple_settings.colorBlack", defaultValue: "Black")
        case "Grey": PolarL10n.string("apple_settings.colorGrey", defaultValue: "Grey")
        default: englishName
        }
    }

    private var isDefaultStyle: Bool {
        let d = PolarSettingsDocument()
        let isDefaultFont = draft.subtitleFont == d.subtitleFont
            || PlayerPreferences.platformDefaultFonts.contains(draft.subtitleFont)
            || draft.subtitleFont.isEmpty
        return draft.subtitleSize == d.subtitleSize
            && draft.subtitleRaise == d.subtitleRaise
            && draft.subtitleColor.caseInsensitiveCompare(d.subtitleColor) == .orderedSame
            && draft.subtitleOpacity == d.subtitleOpacity
            && draft.subtitleOutline == d.subtitleOutline
            && draft.subtitleOutlineColor.caseInsensitiveCompare(d.subtitleOutlineColor) == .orderedSame
            && draft.subtitleBackground == d.subtitleBackground
            && isDefaultFont
            && draft.subtitleFontFromSubtitles == d.subtitleFontFromSubtitles
            && abs(defaultDelay) < 0.01
    }

    private var subtitleModeTitle: String {
        switch draft.subtitleMode {
        case "foreign": PolarL10n.string("apple_settings.showSubtitlesForeign", defaultValue: "Only for Foreign Audio")
        default: PolarL10n.string("apple_settings.showSubtitlesAlways", defaultValue: "Always")
        }
    }

    var body: some View {
        List {
            Section {
                Picker(PolarL10n.string("apple_settings.defaultAudioLabel", defaultValue: "Default Audio"), selection: binding(\.audioLanguage)) {
                    ForEach(audioChoices, id: \.0) { code, name in
                        Text(name).tag(code)
                    }
                }
                Picker(PolarL10n.string("apple_settings.defaultSubtitlesLabel", defaultValue: "Default Subtitles"), selection: binding(\.subtitleLanguage)) {
                    ForEach(SettingsLanguages.choices(current: draft.subtitleLanguage, none: L10n.Common.off), id: \.0) { code, name in
                        Text(name).tag(code)
                    }
                }
                if !draft.subtitleLanguage.isEmpty {
                    SettingsMenuPickerRow(
                        PolarL10n.string("apple_settings.showSubtitlesLabel", defaultValue: "Show Subtitles"),
                        selection: binding(\.subtitleMode),
                        selectedTitle: subtitleModeTitle
                    ) {
                        Text(PolarL10n.string("apple_settings.showSubtitlesAlways", defaultValue: "Always")).tag("always")
                        Text(PolarL10n.string("apple_settings.showSubtitlesForeign", defaultValue: "Only for Foreign Audio")).tag("foreign")
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.preferredLanguagesHeader", defaultValue: "Preferred languages"))
            }
            .polarGroupedRow()

            Section {
                SettingsSubtitlePreview(style: draft)
                    .listRowInsets(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))

                Picker(PolarL10n.string("apple_settings.subtitleFontLabel", defaultValue: "Font"), selection: binding(\.subtitleFont)) {
                    ForEach(fonts, id: \.0) { font, label in
                        Text(label).tag(font)
                    }
                }
                Toggle(PolarL10n.string("apple_settings.keepStyledSubtitlesFont", defaultValue: "Keep Styled Subtitles' Own Font"), isOn: binding(\.subtitleFontFromSubtitles))
                    .tint(accent)
                Stepper(value: binding(\.subtitleSize), in: 50...200, step: 10) {
                    Text(
                        PolarL10n.format(
                            "apple_settings.subtitleSizePercent",
                            defaultValue: "Size: %1$lld%%",
                            Int64(draft.subtitleSize)
                        )
                    )
                    .monospacedDigit()
                }
                Stepper(value: binding(\.subtitleRaise), in: 0...40, step: 5) {
                    Text(
                        draft.subtitleRaise == 0
                            ? PolarL10n.string("apple_settings.subtitlePositionBottom", defaultValue: "Position: Bottom")
                            : PolarL10n.format(
                                "apple_settings.subtitleVerticalLiftPercent",
                                defaultValue: "Vertical Lift: +%1$lld%%",
                                Int64(draft.subtitleRaise)
                            )
                    )
                        .monospacedDigit()
                }
                Stepper(value: binding(\.subtitleOpacity), in: 20...100, step: 10) {
                    Text(
                        PolarL10n.format(
                            "apple_settings.subtitleTextOpacityPercent",
                            defaultValue: "Text Opacity: %1$lld%%",
                            Int64(draft.subtitleOpacity)
                        )
                    )
                    .monospacedDigit()
                }

                swatchRow(
                    title: PolarL10n.string("apple_settings.subtitleColorLabel", defaultValue: "Color"),
                    options: colors,
                    selected: draft.subtitleColor
                ) { hex in
                    draft.subtitleColor = hex
                    model.saveSettings(draft)
                }

                Picker(PolarL10n.string("apple_settings.subtitleOutlineLabel", defaultValue: "Outline"), selection: binding(\.subtitleOutline)) {
                    Text(L10n.Common.none).tag("none")
                    Text(PolarL10n.string("apple_settings.subtitleOutlineThin", defaultValue: "Thin")).tag("thin")
                    Text(PolarL10n.string("apple_settings.subtitleOutlineMedium", defaultValue: "Medium")).tag("medium")
                    Text(PolarL10n.string("apple_settings.subtitleOutlineThick", defaultValue: "Thick")).tag("thick")
                }

                if draft.subtitleOutline != "none" {
                    swatchRow(
                        title: PolarL10n.string("apple_settings.subtitleOutlineColorLabel", defaultValue: "Outline Color"),
                        options: outlineColors,
                        selected: draft.subtitleOutlineColor
                    ) { hex in
                        draft.subtitleOutlineColor = hex
                        model.saveSettings(draft)
                    }
                }

                Stepper(value: binding(\.subtitleBackground), in: 0...100, step: 10) {
                    Text(
                        draft.subtitleBackground == 0
                            ? PolarL10n.string("apple_settings.subtitleBackgroundOff", defaultValue: "Background Box: Off")
                            : PolarL10n.format(
                                "apple_settings.subtitleBackgroundPercent",
                                defaultValue: "Background Box: %1$lld%%",
                                Int64(draft.subtitleBackground)
                            )
                    )
                        .monospacedDigit()
                }

                Stepper(
                    value: Binding(
                        get: { defaultDelay },
                        set: { defaultDelay = (($0 * 10).rounded() / 10) }
                    ),
                    in: -5.0...5.0,
                    step: 0.1
                ) {
                    HStack {
                        Text(PolarL10n.string("apple_settings.subtitleDefaultDelayLabel", defaultValue: "Default Delay"))
                        Spacer()
                        Text(
                            abs(defaultDelay) < 0.05
                                ? PolarL10n.format("apple_settings.delaySecondsZero", defaultValue: "%1$@s", PolarL10n.shared.formatNumber(0.0, maxFractionDigits: 1))
                                : (
                                    defaultDelay > 0
                                        ? PolarL10n.format("apple_settings.delaySecondsPositive", defaultValue: "+%1$@s", PolarL10n.shared.formatNumber(abs(defaultDelay), maxFractionDigits: 1))
                                        : PolarL10n.format("apple_settings.delaySecondsNegative", defaultValue: "-%1$@s", PolarL10n.shared.formatNumber(abs(defaultDelay), maxFractionDigits: 1))
                                )
                        )
                            .foregroundStyle(PolarColors.inkSecondary)
                            .monospacedDigit()
                    }
                }

                Button(PolarL10n.string("apple_settings.resetSubtitleStyle", defaultValue: "Reset Subtitle Style to Default"), role: .destructive) {
                    let d = PolarSettingsDocument()
                    draft.subtitleSize = d.subtitleSize
                    draft.subtitleRaise = d.subtitleRaise
                    draft.subtitleColor = d.subtitleColor
                    draft.subtitleOpacity = d.subtitleOpacity
                    draft.subtitleOutline = d.subtitleOutline
                    draft.subtitleOutlineColor = d.subtitleOutlineColor
                    draft.subtitleBackground = d.subtitleBackground
                    draft.subtitleFont = d.subtitleFont
                    draft.subtitleFontFromSubtitles = d.subtitleFontFromSubtitles
                    defaultDelay = 0.0
                    model.saveSettings(draft)
                }
                .disabled(isDefaultStyle)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.subtitleStyleHeader", defaultValue: "Subtitle style"))
            } footer: {
                Text(PolarL10n.string("apple_settings.subtitleFontFooter", defaultValue: "The font applies to plain subtitles, and to styled (ASS/SSA) ones when they don't keep their own. OpenDyslexic is licensed under the SIL Open Font License 1.1 (see About & Credits)."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                Toggle(PolarL10n.string("apple_settings.boostDialogue", defaultValue: "Boost Dialogue"), isOn: $dialogueBoost)
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.evenOutVolume", defaultValue: "Even Out Volume"), isOn: $volumeLeveling)
                    .tint(accent)
                Picker(PolarL10n.string("apple_settings.dynamicRangeLabel", defaultValue: "Dynamic Range"), selection: $drcProfile) {
                    Text(PolarL10n.string("apple_settings.drcPure", defaultValue: "Pure")).tag("pure")
                    Text(PolarL10n.string("apple_settings.drcLivingRoom", defaultValue: "Living Room")).tag("livingRoom")
                    Text(PolarL10n.string("apple_settings.drcLateNight", defaultValue: "Late Night")).tag("lateNight")
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.soundDefaultsHeader", defaultValue: "Sound defaults (libmpv)"))
            } footer: {
                Text(PolarL10n.string("apple_settings.soundDefaultsFooter", defaultValue: "Applies to this device's speakers when playing with libmpv."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(L10n.Settings.Section.subtitles)
        .scrollDismissesKeyboard(.interactively)
        .sensoryFeedback(.selection, trigger: draft.subtitleColor)
        .sensoryFeedback(.selection, trigger: draft.subtitleOutlineColor)
        .onAppear {
            draft = model.settings
            syncSoundFromPlayerTune()
        }
        .onChange(of: model.settings) { _, updated in draft = updated }
        .onChange(of: dialogueBoost) { _, _ in syncSoundToPlayerTune() }
        .onChange(of: volumeLeveling) { _, _ in syncSoundToPlayerTune() }
        .onChange(of: drcProfile) { _, _ in syncSoundToPlayerTune() }
    }

    private func syncSoundFromPlayerTune() {
        guard UserDefaults.standard.dictionary(forKey: "polarity.player.tune.v1") != nil else { return }
        isSyncingTune = true
        let tune = PlayerTuneState.loadSaved()
        let nextDrc: String = switch tune.drcProfile {
        case .pure: "pure"
        case .lateNight: "lateNight"
        case .livingRoom: "livingRoom"
        }
        if dialogueBoost != tune.dialogueBoost { dialogueBoost = tune.dialogueBoost }
        if volumeLeveling != tune.volumeLeveling { volumeLeveling = tune.volumeLeveling }
        if drcProfile != nextDrc { drcProfile = nextDrc }
        Task { @MainActor in
            isSyncingTune = false
        }
    }

    private func syncSoundToPlayerTune() {
        guard !isSyncingTune else { return }
        let existing = PlayerTuneState.loadSaved()
        var tune = existing
        tune.dialogueBoost = dialogueBoost
        tune.volumeLeveling = volumeLeveling
        tune.drcProfile = switch drcProfile {
        case "pure": .pure
        case "lateNight": .lateNight
        default: .livingRoom
        }
        guard tune != existing else { return }
        tune.save()
    }

    private func swatchRow(
        title: String,
        options: [(String, String)],
        selected: String,
        pick: @escaping (String) -> Void
    ) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) {
                Text(title)
                    .fixedSize(horizontal: true, vertical: false)
                Spacer(minLength: 8)
                colorSwatches(options, selected: selected, pick: pick)
            }
            VStack(alignment: .leading, spacing: 6) {
                Text(title)
                ScrollView(.horizontal, showsIndicators: false) {
                    colorSwatches(options, selected: selected, pick: pick)
                }
                .scrollBounceBehavior(.basedOnSize)
            }
            .padding(.vertical, 2)
        }
    }

    private func colorSwatches(
        _ options: [(String, String)],
        selected: String,
        pick: @escaping (String) -> Void
    ) -> some View {
        HStack(spacing: 0) {
            ForEach(options, id: \.0) { hex, name in
                let isSelected = hex.caseInsensitiveCompare(selected) == .orderedSame
                Button {
                    pick(hex)
                } label: {
                    ZStack {
                        Circle()
                            .fill(Color(polarHex: hex))
                            .frame(width: 26, height: 26)
                            .overlay(
                                Circle()
                                    .strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.75)
                            )
                            .padding(2)
                            .overlay(
                                Circle()
                                    .strokeBorder(PolarColors.ink, lineWidth: isSelected ? 2 : 0)
                            )
                    }
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
                }
                .frame(minWidth: 44, minHeight: 44)
                .buttonStyle(.plain)
                .accessibilityLabel(localizedColorName(name))
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            }
        }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

/// Live subtitle preview canvas mirroring the player's rendering (`SubtitlePreview`).
private struct SettingsSubtitlePreview: View {
    let style: PolarSettingsDocument
    @Environment(\.motionReduced) private var reduceMotion

    var body: some View {
        let size = 16.5 * Double(style.subtitleSize) / 100
        let outline: CGFloat = ["thin": 0.8, "medium": 1.3, "thick": 1.9][style.subtitleOutline] ?? 0
        let ink = Color(polarHex: style.subtitleOutlineColor)

        ZStack {
            LinearGradient(
                colors: [Color(red: 0.063, green: 0.063, blue: 0.078), Color(red: 0.020, green: 0.020, blue: 0.027)],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )

            Text(PolarL10n.string("apple_settings.subtitlePreviewSample", defaultValue: "This is how your subtitles will look."))
                .font(previewFont(size: size))
                .foregroundStyle(Color(polarHex: style.subtitleColor).opacity(Double(style.subtitleOpacity) / 100))
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: outline, y: 0)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: -outline, y: 0)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: 0, y: outline)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: 0, y: -outline)
                .shadow(color: .black.opacity(outline > 0 || style.subtitleBackground > 0 ? 0.6 : 0), radius: 1, y: 1)
                .padding(.horizontal, style.subtitleBackground > 0 ? 8 : 0)
                .padding(.vertical, style.subtitleBackground > 0 ? 3 : 0)
                .background(
                    Color.black.opacity(Double(style.subtitleBackground) / 100),
                    in: RoundedRectangle(cornerRadius: 4, style: .continuous)
                )
                .multilineTextAlignment(.center)
                .frame(maxHeight: .infinity, alignment: .bottom)
                .padding(.bottom, 12 + CGFloat(style.subtitleRaise) * 0.85)
                .padding(.horizontal, 12)
        }
        .frame(height: 112)
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.75)
        )
        .animation(reduceMotion ? nil : .spring(duration: 0.28, bounce: 0), value: style)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(PolarL10n.string("apple_settings.subtitlePreviewAccessibility", defaultValue: "Subtitle preview"))
    }

    private func previewFont(size: Double) -> Font {
        if PlayerPreferences.platformDefaultFonts.contains(style.subtitleFont) || style.subtitleFont.isEmpty {
            return .custom("Helvetica Neue", size: size).weight(.semibold)
        }
        if style.subtitleFont == "OpenDyslexic" {
            return .custom("OpenDyslexic-Regular", size: size)
        }
        if style.subtitleFont == "Polarity Sans" {
            return .custom(PolarFont.faceName(for: .semibold), size: size)
        }
        return .custom(style.subtitleFont, size: size)
    }
}

// MARK: - Sources Settings

struct SourcesSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n
    @State private var draft = PolarSettingsDocument()

    private let autoTagChoices: [(key: String, label: String)] = [
        ("dv", "Dolby Vision"),
        ("hdr10+", "HDR10+"),
        ("hdr", "HDR"),
        ("remux", "Remux"),
        ("atmos", "Atmos"),
        ("truehd", "TrueHD"),
        ("dts:x", "DTS:X"),
        ("dts-hd", "DTS-HD"),
        ("7.1", "7.1"),
        ("5.1", "5.1"),
        ("hevc", "HEVC"),
        ("av1", "AV1"),
    ]

    private var screenLabel: String {
        let bounds = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first?.screen.nativeBounds ?? CGRect(x: 0, y: 0, width: 1179, height: 2556)
        let shortEdge = Int(min(bounds.width, bounds.height))
        return shortEdge >= 2160 ? "4K" : "\(shortEdge)p"
    }

    private var parsedKeywords: [String] {
        draft.excludeKeywords
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
    }

    var body: some View {
        List {
            Section {
                Toggle(PolarL10n.string("apple_settings.autoPickBestSource", defaultValue: "Auto-Pick Best Match Source"), isOn: binding(\.autoPickSource))
                    .tint(accent)
                Picker(PolarL10n.string("apple_settings.sortSourcesByLabel", defaultValue: "Sort Sources By"), selection: binding(\.sourceSort)) {
                    Text(PolarL10n.string("apple_settings.sortSourcesBestMatch", defaultValue: "Best Match")).tag("best")
                    Text(PolarL10n.string("apple_settings.sortSourcesHighestQuality", defaultValue: "Highest Quality")).tag("quality")
                    Text(PolarL10n.string("apple_settings.sortSourcesLargestFile", defaultValue: "Largest File")).tag("sizeDesc")
                    Text(PolarL10n.string("apple_settings.sortSourcesSmallestFile", defaultValue: "Smallest File")).tag("sizeAsc")
                }
                Toggle(isOn: binding(\.preferScreenResolution)) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(PolarL10n.string("apple_settings.matchScreenResolution", defaultValue: "Match My Screen Resolution"))
                        Text(PolarL10n.format("apple_settings.thisScreenResolutionCaption", defaultValue: "This screen is %1$@", screenLabel))
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                }
                .tint(accent)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.selectionRankingHeader", defaultValue: "Selection & ranking"))
            }
            .polarGroupedRow()

            Section {
                Picker(PolarL10n.string("apple_settings.maxResolutionLabel", defaultValue: "Max Resolution"), selection: binding(\.maxResolution)) {
                    Text(PolarL10n.string("apple_settings.maxResolutionAny", defaultValue: "Any (No Limit)")).tag(0)
                    Text(PolarL10n.string("apple_settings.maxResolution4k", defaultValue: "4K (2160p)")).tag(2160)
                    Text(PolarL10n.string("apple_settings.maxResolution1440", defaultValue: "1440p")).tag(1440)
                    Text(PolarL10n.string("apple_settings.maxResolution1080", defaultValue: "1080p (Full HD)")).tag(1080)
                    Text(PolarL10n.string("apple_settings.maxResolution720", defaultValue: "720p (HD)")).tag(720)
                    Text(PolarL10n.string("apple_settings.maxResolution480", defaultValue: "480p (SD)")).tag(480)
                }
                Stepper(value: binding(\.maxMovieSizeGb), in: 0...100, step: 2) {
                    Text(
                        draft.maxMovieSizeGb == 0
                            ? PolarL10n.string("apple_settings.maxMovieSizeAny", defaultValue: "Max Movie Size: Any")
                            : PolarL10n.format(
                                "apple_settings.maxMovieSizeGb",
                                defaultValue: "Max Movie Size: %1$lld GB",
                                Int64(draft.maxMovieSizeGb.rounded())
                            )
                    )
                        .monospacedDigit()
                }
                Stepper(value: binding(\.maxEpisodeSizeGb), in: 0...30, step: 1) {
                    Text(
                        draft.maxEpisodeSizeGb == 0
                            ? PolarL10n.string("apple_settings.maxEpisodeSizeAny", defaultValue: "Max Episode Size: Any")
                            : PolarL10n.format(
                                "apple_settings.maxEpisodeSizeGb",
                                defaultValue: "Max Episode Size: %1$lld GB",
                                Int64(draft.maxEpisodeSizeGb.rounded())
                            )
                    )
                        .monospacedDigit()
                }
                Toggle(PolarL10n.string("apple_settings.hideCamReleases", defaultValue: "Hide CAM / Telesync Releases"), isOn: binding(\.hideCam))
                    .tint(accent)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.qualityGuardrailsHeader", defaultValue: "Quality & size guardrails"))
            }
            .polarGroupedRow()

            Section {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 105), spacing: 8)], spacing: 8) {
                    ForEach(autoTagChoices, id: \.key) { item in
                        let selected = draft.sourceAutoTags.contains(item.key)
                        Button {
                            toggleAutoTag(item.key)
                        } label: {
                            Text(item.label)
                                .font(.polar(.caption, weight: .semibold))
                                .frame(maxWidth: .infinity, minHeight: 44)
                                .padding(.horizontal, 10)
                                .background(
                                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                                        .fill(selected ? PolarColors.pillLight : PolarColors.fill2)
                                )
                                .overlay(
                                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                                        .strokeBorder(selected ? Color.clear : PolarColors.hairline, lineWidth: 0.75)
                                )
                                .foregroundStyle(selected ? PolarColors.pillInk : PolarColors.ink)
                                .contentShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
                .padding(.vertical, 4)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.turnOnWhenAvailableHeader", defaultValue: "Turn on when available"))
            } footer: {
                Text(PolarL10n.string("apple_settings.turnOnWhenAvailableFooter", defaultValue: "Automatically enables matching feature filter chips in the source picker when a title has them."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                Toggle(PolarL10n.string("apple_settings.filtersHideOtherSources", defaultValue: "Filters Hide Other Sources"), isOn: binding(\.sourceFiltersHide))
                    .tint(accent)
            } footer: {
                Text(PolarL10n.string("apple_settings.filtersHideOtherSourcesFooter", defaultValue: "When off, filters in the source list sort matching sources first instead of hiding the rest."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                HStack {
                    TextField(
                        PolarL10n.string("apple_settings.excludeKeywordsPlaceholder", defaultValue: "e.g. HC, 3D, KORSUB"),
                        text: Binding(
                            get: { draft.excludeKeywords },
                            set: { newValue in
                                draft.excludeKeywords = newValue
                                model.saveSettingsDebounced(draft)
                            }
                        )
                    )
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .onSubmit {
                            model.flushPendingSettingsWrite()
                        }
                    if !draft.excludeKeywords.isEmpty {
                        Button {
                            draft.excludeKeywords = ""
                            model.saveSettings(draft)
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .foregroundStyle(PolarColors.inkTertiary)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(PolarL10n.string("apple_settings.clearExcludedKeywordsAccessibility", defaultValue: "Clear excluded keywords"))
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.hideSourcesContainingHeader", defaultValue: "Hide sources containing"))
            } footer: {
                if parsedKeywords.isEmpty {
                    Text(PolarL10n.string("apple_settings.excludeKeywordsEmptyFooter", defaultValue: "Comma-separated whole words to hide when ranking stream results."))
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                } else {
                    Text(
                        PolarL10n.format(
                            "apple_settings.hidingKeywordsFooter",
                            defaultValue: parsedKeywords.count == 1
                                ? "Hiding %1$lld keyword: %2$@."
                                : "Hiding %1$lld keywords: %2$@.",
                            Int64(parsedKeywords.count),
                            parsedKeywords.joined(separator: ", ")
                        )
                    )
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }
            .polarGroupedRow()
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(L10n.Settings.Section.sources)
        .scrollDismissesKeyboard(.interactively)
        .onAppear { draft = model.settings }
        .onChange(of: model.settings) { _, updated in draft = updated }
        .onDisappear { model.flushPendingSettingsWrite() }
    }

    private func toggleAutoTag(_ tag: String) {
        if let idx = draft.sourceAutoTags.firstIndex(of: tag) {
            draft.sourceAutoTags.remove(at: idx)
        } else {
            draft.sourceAutoTags.append(tag)
        }
        model.saveSettings(draft)
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Anime Settings

struct AnimeSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n
    @State private var draft = PolarSettingsDocument()

    @AppStorage("polarity.prefs.animeTitles") private var animeTitles = "english"
    @AppStorage("polarity.prefs.animeScoreFormat") private var animeScoreFormat = "ten"
    @AppStorage("polarity.prefs.animeCardCountdown") private var animeCardCountdown = true
    @AppStorage("polarity.prefs.animeSkipFiller") private var animeSkipFiller = false
    @AppStorage("polarity.prefs.animeHideRecaps") private var animeHideRecaps = false
    @AppStorage("polarity.prefs.animeSpoilerTags") private var animeSpoilerTags = false

    /// Audio: Same as other titles, Original language, the usual anime languages, Default, then the rest.
    private var audioChoices: [(String, String)] {
        let pinned = ["ja", "en", "zh", "ko"]
        let all = SettingsLanguages.choices(current: draft.animeAudioLanguage, none: L10n.Common.default)
        return [
            ("same", PolarL10n.string("apple_settings.sameAsOtherTitles", defaultValue: "Same as Other Titles")),
            ("original", PolarL10n.string("apple_settings.originalLanguage", defaultValue: "Original Language")),
        ]
            + pinned.map { ($0, SettingsLanguages.name($0)) }
            + [all[0]]
            + all.dropFirst().filter { !pinned.contains($0.0) }
    }

    private var subtitleChoices: [(String, String)] {
        [("same", PolarL10n.string("apple_settings.sameAsOtherTitles", defaultValue: "Same as Other Titles"))]
            + SettingsLanguages.choices(current: draft.animeSubtitleLanguage, none: L10n.Common.off)
    }

    private var selectedAudioTitle: String {
        audioChoices.first(where: { $0.0 == draft.animeAudioLanguage })?.1
            ?? PolarL10n.string("apple_settings.sameAsOtherTitles", defaultValue: "Same as Other Titles")
    }

    private var selectedSubtitleTitle: String {
        subtitleChoices.first(where: { $0.0 == draft.animeSubtitleLanguage })?.1
            ?? PolarL10n.string("apple_settings.sameAsOtherTitles", defaultValue: "Same as Other Titles")
    }

    private var animeTitlesLabel: String {
        switch animeTitles {
        case "romaji": PolarL10n.string("apple_settings.animeTitlesRomaji", defaultValue: "Romaji")
        case "native": PolarL10n.string("apple_settings.animeTitlesNative", defaultValue: "Japanese")
        default: PolarL10n.string("apple_settings.animeTitlesEnglish", defaultValue: "English")
        }
    }

    private var animeScoreFormatLabel: String {
        switch animeScoreFormat {
        case "percent": PolarL10n.string("apple_settings.animeScorePercentage", defaultValue: "Percentage (86%)")
        default: PolarL10n.string("apple_settings.animeScoreOutOfTen", defaultValue: "Out of 10 (8.6)")
        }
    }

    var body: some View {
        List {
            Section {
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.animeAudioLabel", defaultValue: "Anime Audio"),
                    selection: binding(\.animeAudioLanguage),
                    selectedTitle: selectedAudioTitle
                ) {
                    ForEach(audioChoices, id: \.0) { code, label in
                        Text(label).tag(code)
                    }
                }
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.animeSubtitlesLabel", defaultValue: "Anime Subtitles"),
                    selection: binding(\.animeSubtitleLanguage),
                    selectedTitle: selectedSubtitleTitle
                ) {
                    ForEach(subtitleChoices, id: \.0) { code, label in
                        Text(label).tag(code)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.animeAudioSubtitlesHeader", defaultValue: "Anime audio & subtitles"))
            }
            .polarGroupedRow()

            Section {
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.animeTitlesLabel", defaultValue: "Anime Titles"),
                    selection: $animeTitles,
                    selectedTitle: animeTitlesLabel
                ) {
                    Text(PolarL10n.string("apple_settings.animeTitlesEnglish", defaultValue: "English")).tag("english")
                    Text(PolarL10n.string("apple_settings.animeTitlesRomaji", defaultValue: "Romaji")).tag("romaji")
                    Text(PolarL10n.string("apple_settings.animeTitlesNative", defaultValue: "Japanese")).tag("native")
                }
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.animeScoreFormatLabel", defaultValue: "Score Format"),
                    selection: $animeScoreFormat,
                    selectedTitle: animeScoreFormatLabel
                ) {
                    Text(PolarL10n.string("apple_settings.animeScoreOutOfTen", defaultValue: "Out of 10 (8.6)")).tag("ten")
                    Text(PolarL10n.string("apple_settings.animeScorePercentage", defaultValue: "Percentage (86%)")).tag("percent")
                }
                Toggle(PolarL10n.string("apple_settings.showAiringCountdowns", defaultValue: "Show Airing Countdowns"), isOn: $animeCardCountdown)
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.tmdbAnimeCatalogs", defaultValue: "TMDB Anime Catalogs"), isOn: binding(\.tmdbAnimeCatalogs))
                    .tint(accent)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.discoveryDisplayHeader", defaultValue: "Discovery & display"))
            } footer: {
                Text(PolarL10n.string("apple_settings.tmdbAnimeCatalogsFooter", defaultValue: "When TMDB Anime Catalogs is enabled (with a TMDB key), evergreen anime shelves use TMDB Discover; otherwise they use AniList. Anime Hub also uses Fribb/anime-lists, Jikan, and AniSkip for franchise grouping, filler/recap badges, and OP/ED skip markers."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                Toggle(PolarL10n.string("apple_settings.skipFillerEpisodes", defaultValue: "Skip Filler Episodes"), isOn: $animeSkipFiller)
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.hideRecapEpisodes", defaultValue: "Hide Recap Episodes"), isOn: $animeHideRecaps)
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.hide4kUpscaleSources", defaultValue: "Hide 4K Upscale Sources"), isOn: binding(\.animeNo4k))
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.showSpoilerTags", defaultValue: "Show Spoiler Tags"), isOn: $animeSpoilerTags)
                    .tint(accent)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.episodesSourcesHeader", defaultValue: "Episodes & sources"))
            }
            .polarGroupedRow()
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(L10n.Settings.Section.anime)
        .scrollDismissesKeyboard(.interactively)
        .onAppear { draft = model.settings }
        .onChange(of: model.settings) { _, updated in draft = updated }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Services & API Keys Settings

private struct PendingKeyRemoval: Identifiable {
    let secretKeyName: String
    let serviceName: String
    var id: String { secretKeyName }
}

struct ServicesSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n

    private var manageSession: SettingsManageSession { .shared }
    @State private var guardianPrompt: GuardianPinPrompt?

    @State private var draft = PolarSettingsDocument()
    @State private var tmdbModules: [String: Bool] = [:]

    private enum SavedKeyNotice: Equatable, Sendable {
        case savedSingle(serviceName: String)
        case savedMultiple(names: [String])
        case removed(serviceName: String)
    }

    @State private var tmdbKey = ""
    @State private var mdblistKey = ""
    @State private var omdbKey = ""
    @State private var seekrKey = ""
    @State private var savedNoticeState: SavedKeyNotice?
    @State private var validationError: String?
    @State private var pendingRemoveKey: PendingKeyRemoval?
    @State private var saveFeedbackNonce = 0
    @State private var modulesExpanded = false

    private var savedNotice: String? {
        guard let state = savedNoticeState else { return nil }
        switch state {
        case let .savedSingle(serviceName):
            return PolarL10n.format(
                "apple_settings.savedSingleKeyNotice",
                defaultValue: "Saved %1$@ API key to Keychain — active index: %2$@.",
                serviceName,
                model.indexSource
            )
        case let .savedMultiple(names):
            return PolarL10n.format(
                "apple_settings.savedMultipleKeysNotice",
                defaultValue: "Saved %1$@ keys to Keychain — active index: %2$@.",
                names.joined(separator: ", "),
                model.indexSource
            )
        case let .removed(serviceName):
            return PolarL10n.format(
                "apple_settings.removedKeyNotice",
                defaultValue: "Removed %1$@ API key from Keychain — active index: %2$@.",
                serviceName,
                model.indexSource
            )
        }
    }

    private var secrets: ConfiguredSecretsInfo { model.secretsStatus }

    private var isRestricted: Bool {
        manageSession.isRestricted(model: model)
    }

    private var isUnlocked: Bool {
        manageSession.isUnlocked(for: model)
    }

    private var guardianProfile: AccountProfile? {
        manageSession.guardianProfile(for: model)
    }

    private var isHardBlockedByLimit: Bool {
        isRestricted && !isUnlocked && guardianProfile == nil
    }

    private var tmdbIndexActive: Bool {
        secrets.hasTmdbKey && draft.tmdbEnabled
    }

    private var hasAnySavedKeys: Bool {
        secrets.hasTmdbKey || secrets.hasMdblistKey || secrets.hasOmdbKey || secrets.hasSeekrKey
    }

    private var pendingKeyCount: Int {
        [tmdbKey, mdblistKey, omdbKey, seekrKey]
            .filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
            .count
    }

    private var showPlainSyncWarning: Bool {
        model.accountStatus.signedIn
            && model.accountStatus.secretsMode == .plain
            && (hasAnySavedKeys || pendingKeyCount > 0)
    }

    private enum ServiceGuardReason {
        case changeTmdbSettings
        case changeMetadataLanguage
        case changeTmdbModules
        case changePreviewSettings
        case changeRatingsDisplay
        case saveApiKeys
        case saveServiceKey(serviceName: String)
        case removeServiceKey(serviceName: String)
        case manage

        var switchProfileError: String {
            switch self {
            case .changeTmdbSettings:
                PolarL10n.string("apple_settings.servicesSwitchTmdbSettings", defaultValue: "Switch to an unrestricted profile to change TMDB settings.")
            case .changeMetadataLanguage:
                PolarL10n.string("apple_settings.servicesSwitchMetadataLanguage", defaultValue: "Switch to an unrestricted profile to change metadata language.")
            case .changeTmdbModules:
                PolarL10n.string("apple_settings.servicesSwitchTmdbModules", defaultValue: "Switch to an unrestricted profile to change TMDB modules.")
            case .changePreviewSettings:
                PolarL10n.string("apple_settings.servicesSwitchPreviewSettings", defaultValue: "Switch to an unrestricted profile to change preview settings.")
            case .changeRatingsDisplay:
                PolarL10n.string("apple_settings.servicesSwitchRatingsDisplay", defaultValue: "Switch to an unrestricted profile to change ratings display.")
            case .saveApiKeys:
                PolarL10n.string("apple_settings.servicesSwitchSaveKeys", defaultValue: "Switch to an unrestricted profile to save API keys.")
            case let .saveServiceKey(serviceName):
                PolarL10n.format("apple_settings.servicesSwitchSaveServiceKey", defaultValue: "Switch to an unrestricted profile to save your %1$@ API key.", serviceName)
            case let .removeServiceKey(serviceName):
                PolarL10n.format("apple_settings.servicesSwitchRemoveServiceKey", defaultValue: "Switch to an unrestricted profile to remove your %1$@ API key.", serviceName)
            case .manage:
                PolarL10n.string("apple_settings.servicesSwitchManage", defaultValue: "Switch to an unrestricted profile to manage services and API keys.")
            }
        }

        func guardianPinSubtitle(guardianName: String) -> String {
            switch self {
            case .changeTmdbSettings:
                PolarL10n.format("apple_settings.servicesPinTmdbSettings", defaultValue: "Enter %1$@'s 4-digit PIN to change TMDB settings.", guardianName)
            case .changeMetadataLanguage:
                PolarL10n.format("apple_settings.servicesPinMetadataLanguage", defaultValue: "Enter %1$@'s 4-digit PIN to change metadata language.", guardianName)
            case .changeTmdbModules:
                PolarL10n.format("apple_settings.servicesPinTmdbModules", defaultValue: "Enter %1$@'s 4-digit PIN to change TMDB modules.", guardianName)
            case .changePreviewSettings:
                PolarL10n.format("apple_settings.servicesPinPreviewSettings", defaultValue: "Enter %1$@'s 4-digit PIN to change preview settings.", guardianName)
            case .changeRatingsDisplay:
                PolarL10n.format("apple_settings.servicesPinRatingsDisplay", defaultValue: "Enter %1$@'s 4-digit PIN to change ratings display.", guardianName)
            case .saveApiKeys:
                PolarL10n.format("apple_settings.servicesPinSaveKeys", defaultValue: "Enter %1$@'s 4-digit PIN to save API keys.", guardianName)
            case let .saveServiceKey(serviceName):
                PolarL10n.format("apple_settings.servicesPinSaveServiceKey", defaultValue: "Enter %1$@'s 4-digit PIN to save your %2$@ API key.", guardianName, serviceName)
            case let .removeServiceKey(serviceName):
                PolarL10n.format("apple_settings.servicesPinRemoveServiceKey", defaultValue: "Enter %1$@'s 4-digit PIN to remove your %2$@ API key.", guardianName, serviceName)
            case .manage:
                PolarL10n.format("apple_settings.servicesPinManage", defaultValue: "Enter %1$@'s 4-digit PIN to manage services and API keys.", guardianName)
            }
        }
    }

    private var tmdbModuleDefs: [(key: String, label: String, caption: String)] {
        [
            ("trailers", PolarL10n.string("apple_settings.tmdbModTrailers", defaultValue: "Trailers"), PolarL10n.string("apple_settings.tmdbModTrailersCaption", defaultValue: "Trailer candidates and extras from TMDB")),
            ("artwork", PolarL10n.string("apple_settings.tmdbModArtwork", defaultValue: "Artwork"), PolarL10n.string("apple_settings.tmdbModArtworkCaption", defaultValue: "Logos, backdrops, and posters from TMDB")),
            ("basicInfo", PolarL10n.string("apple_settings.tmdbModBasicInfo", defaultValue: "Basic Info"), PolarL10n.string("apple_settings.tmdbModBasicInfoCaption", defaultValue: "Descriptions, genres, and ratings")),
            ("details", L10n.Detail.details, PolarL10n.string("apple_settings.tmdbModDetailsCaption", defaultValue: "Runtime, status, country, and certification")),
            ("credits", PolarL10n.string("apple_settings.tmdbModCredits", defaultValue: "Credits"), PolarL10n.string("apple_settings.tmdbModCreditsCaption", defaultValue: "Cast with photos, director, and writers")),
            ("productions", PolarL10n.string("apple_settings.tmdbModProductions", defaultValue: "Productions"), PolarL10n.string("apple_settings.tmdbModProductionsCaption", defaultValue: "Production companies for movies")),
            ("networks", PolarL10n.string("apple_settings.tmdbModNetworks", defaultValue: "Networks"), PolarL10n.string("apple_settings.tmdbModNetworksCaption", defaultValue: "Networks for series")),
            ("episodes", L10n.Detail.episodes, PolarL10n.string("apple_settings.tmdbModEpisodesCaption", defaultValue: "Episode titles, overviews, stills, and ratings")),
            ("moreLikeThis", L10n.Detail.moreLikeThis, PolarL10n.string("apple_settings.tmdbModMoreLikeThisCaption", defaultValue: "TMDB recommendations on title pages")),
            ("collections", PolarL10n.string("apple_settings.tmdbModCollections", defaultValue: "Collections"), PolarL10n.string("apple_settings.tmdbModCollectionsCaption", defaultValue: "Movie collections in release order")),
        ]
    }

    var body: some View {
        List {
            if isRestricted {
                manageGateNoticeSection
            }

            if model.accountStatus.signedIn && model.accountStatus.hasUnopenedSecrets {
                Section {
                    VStack(alignment: .leading, spacing: 10) {
                        PolarNoticeCard(
                            icon: "lock.trianglebadge.exclamationmark.fill",
                            title: PolarL10n.string("apple_settings.syncedKeysLockedTitle", defaultValue: "Synced Keys Are Locked"),
                            message: PolarL10n.string("apple_settings.syncedKeysLockedMessage", defaultValue: "Your account's API keys are encrypted with a passphrase this device doesn't have yet. Unlock them in Account Settings before editing keys."),
                            tint: PolarColors.warning
                        )
                        NavigationLink {
                            AccountSettingsView(model: model)
                        } label: {
                            HStack {
                                Text(PolarL10n.string("apple_settings.unlockInAccountSettings", defaultValue: "Unlock in Account Settings"))
                                    .font(.polar(14, weight: .semibold, relativeTo: .subheadline))
                                    .foregroundStyle(PolarColors.ink)
                                Spacer()
                                Image(systemName: "chevron.forward")
                                    .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                            .padding(.horizontal, 16)
                            .padding(.vertical, 12)
                            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        }
                        .buttonStyle(.plain)
                    }
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            }

            if showPlainSyncWarning {
                Section {
                    VStack(alignment: .leading, spacing: 10) {
                        PolarNoticeCard(
                            icon: "exclamationmark.shield.fill",
                            title: PolarL10n.string("apple_settings.keysSyncWithoutPassphraseTitle", defaultValue: "Keys Sync Without a Passphrase"),
                            message: PolarL10n.string("apple_settings.keysSyncWithoutPassphraseServicesMessage", defaultValue: "API keys on this profile sync using standard account storage. Add a sync passphrase in Account Settings to encrypt them end-to-end before upload."),
                            tint: PolarColors.warning
                        )
                        NavigationLink {
                            AccountSettingsView(model: model)
                        } label: {
                            HStack {
                                Text(PolarL10n.string("apple_settings.setSyncPassphraseAction", defaultValue: "Set a Sync Passphrase"))
                                    .font(.polar(14, weight: .semibold, relativeTo: .subheadline))
                                    .foregroundStyle(PolarColors.ink)
                                Spacer()
                                Image(systemName: "chevron.forward")
                                    .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                            .padding(.horizontal, 16)
                            .padding(.vertical, 12)
                            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        }
                        .buttonStyle(.plain)
                    }
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            }

            if let savedNotice {
                Section {
                    PolarNoticeCard(
                        icon: "checkmark.circle.fill",
                        message: savedNotice,
                        tint: PolarColors.good
                    )
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            }

            if let validationError {
                Section {
                    PolarNoticeCard(
                        icon: "exclamationmark.triangle.fill",
                        message: validationError,
                        tint: PolarColors.danger
                    )
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            }

            Section {
                Toggle(PolarL10n.string("apple_settings.enableTmdbIndex", defaultValue: "Enable TMDB Index"), isOn: Binding(
                    get: { tmdbIndexActive },
                    set: { enabled in
                        guardMutation(reason: .changeTmdbSettings) {
                            draft.tmdbEnabled = enabled
                            model.saveSettings(draft)
                        }
                    }
                ))
                .tint(accent)
                .disabled(!secrets.hasTmdbKey || isHardBlockedByLimit)

                keyEntryRow(
                    title: PolarL10n.string("apple_settings.tmdbApiKeyTitle", defaultValue: "TMDB API Key"),
                    placeholder: secrets.hasTmdbKey
                        ? PolarL10n.string("apple_settings.enterNewKeyToReplace", defaultValue: "Enter new key to replace")
                        : PolarL10n.string("apple_settings.pasteTmdbKeyPlaceholder", defaultValue: "Paste TMDB API key"),
                    text: $tmdbKey,
                    isSaved: secrets.hasTmdbKey,
                    secretKeyName: "tmdbKey",
                    serviceName: "TMDB"
                )

                Picker(selection: guardedBinding(\.language, reason: .changeMetadataLanguage)) {
                    ForEach(SettingsLanguages.metadataChoices(current: draft.language), id: \.0) { code, label in
                        Text(label).tag(code)
                    }
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L10n.Settings.MetadataLanguage.title)
                            .foregroundStyle(PolarColors.ink)
                        Text(L10n.Settings.MetadataLanguage.caption)
                            .font(.polar(.caption2))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                }
                .disabled(isHardBlockedByLimit)

                DisclosureGroup(PolarL10n.string("apple_settings.tmdbMetadataModules", defaultValue: "TMDB Metadata Modules"), isExpanded: $modulesExpanded) {
                    Toggle(PolarL10n.string("apple_settings.animeCatalogsToggle", defaultValue: "Anime Catalogs"), isOn: Binding(
                        get: { tmdbIndexActive && draft.tmdbAnimeCatalogs },
                        set: { enabled in
                            guardMutation(reason: .changeTmdbModules) {
                                draft.tmdbAnimeCatalogs = enabled
                                model.saveSettings(draft)
                            }
                        }
                    ))
                    .tint(accent)
                    .disabled(!tmdbIndexActive || isHardBlockedByLimit)

                    ForEach(tmdbModuleDefs, id: \.key) { mod in
                        Toggle(isOn: Binding(
                            get: { tmdbIndexActive && (tmdbModules[mod.key] ?? true) },
                            set: { enabled in
                                guardMutation(reason: .changeTmdbModules) {
                                    tmdbModules[mod.key] = enabled
                                    let snapshot = tmdbModules
                                    Task {
                                        await persistTmdbModules(snapshot)
                                    }
                                }
                            }
                        )) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(mod.label)
                                    .foregroundStyle(PolarColors.ink)
                                Text(mod.caption)
                                    .font(.polar(.caption2))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                        }
                        .tint(accent)
                        .disabled(!tmdbIndexActive || isHardBlockedByLimit)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(
                    PolarL10n.format("apple_settings.tmdbActiveIndexHeader", defaultValue: "TMDB (active index: %1$@)", model.indexSource)
                )
            } footer: {
                Text(PolarL10n.string("apple_settings.apiKeysKeychainFooter", defaultValue: "API keys are stored securely in the iOS Keychain vault and never written in plaintext."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                keyEntryRow(
                    title: PolarL10n.string("apple_settings.mdblistApiKeyTitle", defaultValue: "MDBList API Key"),
                    placeholder: secrets.hasMdblistKey
                        ? PolarL10n.string("apple_settings.enterNewKeyToReplace", defaultValue: "Enter new key to replace")
                        : PolarL10n.string("apple_settings.pasteMdblistKeyPlaceholder", defaultValue: "Paste MDBList key (optional)"),
                    text: $mdblistKey,
                    isSaved: secrets.hasMdblistKey,
                    secretKeyName: "mdblistKey",
                    serviceName: "MDBList"
                )
                keyEntryRow(
                    title: PolarL10n.string("apple_settings.omdbApiKeyTitle", defaultValue: "OMDb API Key"),
                    placeholder: secrets.hasOmdbKey
                        ? PolarL10n.string("apple_settings.enterNewKeyToReplace", defaultValue: "Enter new key to replace")
                        : PolarL10n.string("apple_settings.pasteOmdbKeyPlaceholder", defaultValue: "Paste OMDb key (optional)"),
                    text: $omdbKey,
                    isSaved: secrets.hasOmdbKey,
                    secretKeyName: "omdbKey",
                    serviceName: "OMDb"
                )
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.criticAudienceScoresHeader", defaultValue: "Critic & audience scores"))
            } footer: {
                Text(PolarL10n.string("apple_settings.criticScoresFooter", defaultValue: "Free keys from mdblist.com and omdbapi.com add IMDb, Rotten Tomatoes, Metacritic, Letterboxd, Trakt, and MAL scores."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                Toggle(PolarL10n.string("apple_settings.showTimelinePreviews", defaultValue: "Show Timeline Previews"), isOn: guardedBinding(\.seekPreviews, reason: .changePreviewSettings))
                    .tint(accent)
                    .disabled(isHardBlockedByLimit)
                keyEntryRow(
                    title: PolarL10n.string("apple_settings.seekrApiKeyTitle", defaultValue: "Seekr API Key"),
                    placeholder: secrets.hasSeekrKey
                        ? PolarL10n.string("apple_settings.enterNewKeyToReplace", defaultValue: "Enter new key to replace")
                        : PolarL10n.string("apple_settings.pasteSeekrKeyPlaceholder", defaultValue: "Paste Seekr key (optional)"),
                    text: $seekrKey,
                    isSaved: secrets.hasSeekrKey,
                    secretKeyName: "seekrKey",
                    serviceName: "Seekr"
                )
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.timelinePreviewsHeader", defaultValue: "Timeline previews (Seekr)"))
            } footer: {
                Text(PolarL10n.string("apple_settings.timelinePreviewsFooter", defaultValue: "Adds instant seek-bar sprite previews when supported for a title."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            if pendingKeyCount > 1 {
                Section {
                    Button {
                        guardMutation(reason: .saveApiKeys) {
                            saveAllPendingKeys()
                        }
                    } label: {
                        HStack {
                            Spacer()
                            Label(
                                PolarL10n.format("apple_settings.saveAllPendingKeys", defaultValue: "Save All Pending Keys (%1$lld)", Int64(pendingKeyCount)),
                                systemImage: "key.fill"
                            )
                            Spacer()
                        }
                    }
                    .buttonStyle(PolarPrimaryPillButtonStyle())
                    .disabled(isHardBlockedByLimit)
                    .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 8, trailing: 16))
                }
                .polarGroupedRow()
            }

            Section {
                Toggle(PolarL10n.string("apple_settings.showTitleRatings", defaultValue: "Show Title Ratings"), isOn: guardedBinding(\.ratingsEnabled, reason: .changeRatingsDisplay))
                    .tint(accent)
                    .disabled(isHardBlockedByLimit)
                Toggle(PolarL10n.string("apple_settings.showRatingsOnHero", defaultValue: "Show Ratings on Hero Banners"), isOn: guardedBinding(\.ratingsOnHero, reason: .changeRatingsDisplay))
                    .tint(accent)
                    .disabled(!draft.ratingsEnabled || isHardBlockedByLimit)
                if draft.ratingsEnabled {
                    Toggle("IMDb", isOn: guardedBinding(\.ratingsImdb, reason: .changeRatingsDisplay))
                        .tint(accent)
                        .disabled(isHardBlockedByLimit)
                    Toggle("TMDB", isOn: guardedBinding(\.ratingsTmdb, reason: .changeRatingsDisplay))
                        .tint(accent)
                        .disabled(isHardBlockedByLimit)
                    Toggle("Rotten Tomatoes", isOn: guardedBinding(\.ratingsRottenTomatoes, reason: .changeRatingsDisplay))
                        .tint(accent)
                        .disabled(isHardBlockedByLimit)
                    Toggle("Metacritic", isOn: guardedBinding(\.ratingsMetacritic, reason: .changeRatingsDisplay))
                        .tint(accent)
                        .disabled(isHardBlockedByLimit)
                    Toggle("Trakt", isOn: guardedBinding(\.ratingsTrakt, reason: .changeRatingsDisplay))
                        .tint(accent)
                        .disabled(isHardBlockedByLimit)
                    Toggle("Letterboxd", isOn: guardedBinding(\.ratingsLetterboxd, reason: .changeRatingsDisplay))
                        .tint(accent)
                        .disabled(isHardBlockedByLimit)
                    Toggle(PolarL10n.string("apple_settings.audienceScoreToggle", defaultValue: "Audience Score"), isOn: guardedBinding(\.ratingsAudience, reason: .changeRatingsDisplay))
                        .tint(accent)
                        .disabled(isHardBlockedByLimit)
                    Toggle("MyAnimeList", isOn: guardedBinding(\.ratingsMal, reason: .changeRatingsDisplay))
                        .tint(accent)
                        .disabled(isHardBlockedByLimit)
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.ratingsDisplayHeader", defaultValue: "Ratings display"))
            }
            .polarGroupedRow()
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(PolarL10n.string("apple_settings.servicesAndKeysTitle", defaultValue: "Services & Keys"))
        .scrollDismissesKeyboard(.interactively)
        .sensoryFeedback(.success, trigger: saveFeedbackNonce)
        .onAppear { reloadState() }
        .onChange(of: model.settings) { _, _ in reloadState() }
        .onChange(of: model.accountStatus.activeProfileId) { _, _ in
            manageSession.revoke()
        }
        .confirmationDialog(
            PolarL10n.format(
                "apple_settings.removeKeyConfirmTitle",
                defaultValue: "Remove %1$@ Key?",
                pendingRemoveKey?.serviceName ?? PolarL10n.string("apple_settings.apiFallbackName", defaultValue: "API")
            ),
            isPresented: Binding(
                get: { pendingRemoveKey != nil },
                set: { if !$0 { pendingRemoveKey = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_settings.removeKeyAction", defaultValue: "Remove Key"), role: .destructive) {
                if let target = pendingRemoveKey {
                    pendingRemoveKey = nil
                    removeKey(secretKeyName: target.secretKeyName, serviceName: target.serviceName)
                }
            }
            Button(L10n.Common.cancel, role: .cancel) { pendingRemoveKey = nil }
        } message: {
            Text(
                PolarL10n.format(
                    "apple_settings.removeKeyConfirmMessage",
                    defaultValue: "This removes your saved %1$@ API key from the iOS Keychain on this profile.",
                    pendingRemoveKey?.serviceName ?? PolarL10n.string("apple_settings.serviceFallbackName", defaultValue: "service")
                )
            )
        }
        .sheet(item: $guardianPrompt) { prompt in
            ProfilePinEntrySheet(
                profile: prompt.guardian,
                model: model,
                title: PolarL10n.string("apple_settings.guardianPinTitle", defaultValue: "Guardian PIN"),
                subtitle: prompt.subtitle
            ) { _ in
                if let activeId = model.activeProfile?.id {
                    manageSession.grant(for: activeId, guardianName: prompt.guardian.name)
                }
                let action = prompt.onAuthorized
                guardianPrompt = nil
                action()
            }
            .polarPreferences(model.appearancePreferences)
            .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
            .tint(PolarColors.ink)
        }
    }

    // MARK: - ManageGate Banner & Guard

    private var manageGateNoticeSection: some View {
        Section {
            if isUnlocked {
                PolarNoticeCard(
                    icon: "lock.open.fill",
                    title: PolarL10n.string("apple_settings.unlockedForManagementTitle", defaultValue: "Unlocked for Management"),
                    message: PolarL10n.format(
                        "apple_settings.unlockedForManagementMessage",
                        defaultValue: "Temporarily unlocked by %1$@ for this restricted profile.",
                        manageSession.unlockedByName ?? PolarL10n.string("apple_settings.guardianFallbackName", defaultValue: "Guardian")
                    ),
                    tint: PolarColors.good
                ) {
                    Button(PolarL10n.string("apple_settings.lockAction", defaultValue: "Lock")) {
                        manageSession.revoke()
                    }
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(PolarColors.fill3, in: Capsule())
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                    .buttonStyle(.plain)
                }
            } else if let guardian = guardianProfile {
                PolarNoticeCard(
                    icon: "lock.shield.fill",
                    title: PolarL10n.string("apple_settings.viewingLimitActive", defaultValue: "Viewing Limit Active"),
                    message: PolarL10n.format(
                        "apple_settings.servicesGuardianNoticeMessage",
                        defaultValue: "Enter %1$@'s PIN to edit services or API keys.",
                        guardian.name
                    ),
                    tint: PolarColors.warning
                ) {
                    Button(PolarL10n.string("apple_settings.unlockAction", defaultValue: "Unlock")) {
                        promptGuardianPin(reason: .manage) {}
                    }
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.pillInk)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(PolarColors.pillLight, in: Capsule())
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                    .buttonStyle(.plain)
                }
            } else {
                PolarNoticeCard(
                    icon: "lock.shield.fill",
                    title: PolarL10n.string("apple_settings.viewingLimitActive", defaultValue: "Viewing Limit Active"),
                    message: PolarL10n.string("apple_settings.servicesRestrictedNoGuardianMessage", defaultValue: "This profile has a viewing limit. Switch to an unrestricted profile to manage services and API keys."),
                    tint: PolarColors.warning
                ) {
                    Button(PolarL10n.string("apple_settings.switchAction", defaultValue: "Switch")) {
                        model.showingProfileSwitcher = true
                    }
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.pillInk)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(PolarColors.pillLight, in: Capsule())
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                    .buttonStyle(.plain)
                }
            }
        }
        .listRowBackground(Color.clear)
        .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
        .listRowSeparator(.hidden)
    }

    private func guardMutation(reason: ServiceGuardReason, action: @escaping @MainActor () -> Void) {
        guard isRestricted else {
            action()
            return
        }
        if isUnlocked {
            action()
            return
        }
        promptGuardianPin(reason: reason, onAuthorized: action)
    }

    private func promptGuardianPin(reason: ServiceGuardReason, onAuthorized: @escaping @MainActor () -> Void) {
        guard let guardian = guardianProfile else {
            validationError = reason.switchProfileError
            return
        }
        guardianPrompt = GuardianPinPrompt(
            guardian: guardian,
            subtitle: reason.guardianPinSubtitle(guardianName: guardian.name),
            onAuthorized: onAuthorized
        )
    }

    // MARK: - Key Entry Row

    @ViewBuilder
    private func keyEntryRow(
        title: String,
        placeholder: String,
        text: Binding<String>,
        isSaved: Bool,
        secretKeyName: String,
        serviceName: String
    ) -> some View {
        let trimmed = text.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines)

        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text(title)
                    .font(.polar(15, weight: .medium, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.ink)
                Spacer()
                if isSaved {
                    Label(PolarL10n.string("apple_settings.savedBadge", defaultValue: "Saved"), systemImage: "checkmark.seal.fill")
                        .font(.polar(.caption2, weight: .semibold))
                        .foregroundStyle(PolarColors.good)
                    Button(L10n.Common.remove, role: .destructive) {
                        guardMutation(reason: .removeServiceKey(serviceName: serviceName)) {
                            pendingRemoveKey = PendingKeyRemoval(secretKeyName: secretKeyName, serviceName: serviceName)
                        }
                    }
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.danger)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                    .buttonStyle(.borderless)
                    .disabled(isHardBlockedByLimit)
                } else {
                    Text(PolarL10n.string("apple_settings.notSetBadge", defaultValue: "Not Set"))
                        .font(.polar(.caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }

            HStack(spacing: 8) {
                SecureField(placeholder, text: text)
                    .font(.polar(.body))
                    .foregroundStyle(PolarColors.ink)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.done)
                    .disabled(isHardBlockedByLimit)
                    .onSubmit {
                        guard !trimmed.isEmpty else { return }
                        guardMutation(reason: .saveServiceKey(serviceName: serviceName)) {
                            saveSingleKey(raw: text.wrappedValue, secretKeyName: secretKeyName, serviceName: serviceName, clearField: { text.wrappedValue = "" })
                        }
                    }
                    .onChange(of: text.wrappedValue) { _, _ in
                        savedNoticeState = nil
                        validationError = nil
                    }

                if trimmed.isEmpty {
                    PolarPasteButton(title: PolarL10n.string("apple_settings.paste", defaultValue: "Paste")) {
                        if let pasted = UIPasteboard.general.string {
                            text.wrappedValue = pasted.trimmingCharacters(in: .whitespacesAndNewlines)
                            savedNoticeState = nil
                            validationError = nil
                        }
                    }
                    .disabled(isHardBlockedByLimit)
                } else {
                    Button {
                        text.wrappedValue = ""
                        validationError = nil
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .foregroundStyle(PolarColors.inkTertiary)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(PolarL10n.format("apple_settings.clearKeyInputAccessibility", defaultValue: "Clear %1$@ key input", serviceName))

                    Button {
                        guardMutation(reason: .saveServiceKey(serviceName: serviceName)) {
                            saveSingleKey(raw: text.wrappedValue, secretKeyName: secretKeyName, serviceName: serviceName, clearField: { text.wrappedValue = "" })
                        }
                    } label: {
                        Text(L10n.Common.save)
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(PolarColors.pillInk)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(PolarColors.pillLight, in: Capsule())
                            .frame(minWidth: 44, minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(isHardBlockedByLimit)
                }
            }
        }
        .padding(.vertical, 3)
    }

    private func reloadState() {
        draft = model.settings
        tmdbModules = SettingsRawStore.tmdbModules(from: model)
    }

    private func validateKeyFormat(_ value: String, serviceName: String) -> String? {
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            return PolarL10n.format("apple_settings.validateKeyEmpty", defaultValue: "Enter a %1$@ API key before saving.", serviceName)
        }
        if trimmed.contains(where: \.isWhitespace) {
            return PolarL10n.format("apple_settings.validateKeyWhitespace", defaultValue: "%1$@ API keys cannot contain spaces or line breaks.", serviceName)
        }
        let lower = trimmed.lowercased()
        if lower.hasPrefix("http://") || lower.hasPrefix("https://") {
            return PolarL10n.format("apple_settings.validateKeyUrl", defaultValue: "Paste the %1$@ API key itself rather than a web address.", serviceName)
        }
        if trimmed.count < 6 {
            return PolarL10n.format("apple_settings.validateKeyTooShort", defaultValue: "That %1$@ API key looks too short. Copy the full key and try again.", serviceName)
        }
        return nil
    }

    private func persistTmdbModules(_ snapshot: [String: Bool]) async {
        guard let patchData = try? JSONSerialization.data(
            withJSONObject: ["tmdbModules": snapshot],
            options: []
        ) else { return }
        if let err = await model.patchRawSettingsObjectAsync(patchData) {
            validationError = err
            reloadState()
        }
    }

    private func applyKeyPatchData(_ patchData: Data, notice: SavedKeyNotice) async {
        let err = await model.patchRawSettingsObjectAsync(patchData)
        reloadState()
        if let err {
            validationError = err
        } else {
            saveFeedbackNonce += 1
            savedNoticeState = notice
        }
    }

    private func saveSingleKey(
        raw: String,
        secretKeyName: String,
        serviceName: String,
        clearField: () -> Void
    ) {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if let err = validateKeyFormat(trimmed, serviceName: serviceName) {
            validationError = err
            return
        }
        validationError = nil
        savedNoticeState = nil
        var patch: [String: Any] = [secretKeyName: trimmed]
        if secretKeyName == "tmdbKey" {
            draft.tmdbEnabled = true
            patch["tmdbEnabled"] = true
        } else if secretKeyName == "seekrKey" {
            draft.seekPreviews = true
            patch["seekPreviews"] = true
        }
        guard let patchData = try? JSONSerialization.data(withJSONObject: patch, options: []) else {
            return
        }
        clearField()
        Task {
            await applyKeyPatchData(patchData, notice: .savedSingle(serviceName: serviceName))
        }
    }

    private func saveAllPendingKeys() {
        var patch: [String: Any] = [:]
        var names: [String] = []
        let candidates: [(String, String, String)] = [
            (tmdbKey, "tmdbKey", "TMDB"),
            (mdblistKey, "mdblistKey", "MDBList"),
            (omdbKey, "omdbKey", "OMDb"),
            (seekrKey, "seekrKey", "Seekr"),
        ]
        for (raw, keyName, label) in candidates {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { continue }
            if let err = validateKeyFormat(trimmed, serviceName: label) {
                validationError = err
                return
            }
            patch[keyName] = trimmed
            names.append(label)
            if keyName == "tmdbKey" {
                draft.tmdbEnabled = true
                patch["tmdbEnabled"] = true
            }
            if keyName == "seekrKey" {
                draft.seekPreviews = true
                patch["seekPreviews"] = true
            }
        }
        guard !patch.isEmpty,
              let patchData = try? JSONSerialization.data(withJSONObject: patch, options: []) else {
            return
        }

        validationError = nil
        savedNoticeState = nil
        tmdbKey = ""
        mdblistKey = ""
        omdbKey = ""
        seekrKey = ""
        let notice: SavedKeyNotice = (names.count == 1 && names.first != nil)
            ? .savedSingle(serviceName: names[0])
            : .savedMultiple(names: names)
        Task {
            await applyKeyPatchData(patchData, notice: notice)
        }
    }

    private func removeKey(secretKeyName: String, serviceName: String) {
        validationError = nil
        savedNoticeState = nil
        let patch: [String: Any] = [secretKeyName: NSNull()]
        guard let patchData = try? JSONSerialization.data(withJSONObject: patch, options: []) else {
            return
        }
        Task {
            await applyKeyPatchData(patchData, notice: .removed(serviceName: serviceName))
        }
    }

    private func guardedBinding<T>(
        _ keyPath: WritableKeyPath<PolarSettingsDocument, T>,
        reason: ServiceGuardReason
    ) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                guardMutation(reason: reason) {
                    draft[keyPath: keyPath] = newValue
                    model.saveSettings(draft)
                }
            }
        )
    }
}

// MARK: - Appearance Settings

struct AppearanceSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n
    @State private var draft = PolarSettingsDocument()
    @State private var customColor: Color = Color(polarHex: PolarColors.defaultAccentHex)
    @State private var isSyncingColor = false

    private var activeAccentHex: String {
        draft.resolvedAccentHex
    }

    private var isCustomAccent: Bool {
        !PolarColors.accents.contains { $0.hex.caseInsensitiveCompare(activeAccentHex) == .orderedSame }
    }

    private var systemResolvedLanguageName: String {
        let code = PolarL10n.resolveCode(for: "")
        return PolarInterfaceLanguage.language(for: code)?.nativeName ?? "English"
    }

    private func localizedAccentName(_ englishLabel: String) -> String {
        switch englishLabel {
        case "Indigo": PolarL10n.string("apple_settings.accentIndigo", defaultValue: "Indigo")
        case "Blue": PolarL10n.string("apple_settings.accentBlue", defaultValue: "Blue")
        case "Teal": PolarL10n.string("apple_settings.accentTeal", defaultValue: "Teal")
        case "Green": PolarL10n.string("apple_settings.colorGreen", defaultValue: "Green")
        case "Yellow": PolarL10n.string("apple_settings.colorYellow", defaultValue: "Yellow")
        case "Orange": PolarL10n.string("apple_settings.accentOrange", defaultValue: "Orange")
        case "Red": PolarL10n.string("apple_settings.accentRed", defaultValue: "Red")
        case "Pink": PolarL10n.string("apple_settings.colorPink", defaultValue: "Pink")
        case "Purple": PolarL10n.string("apple_settings.accentPurple", defaultValue: "Purple")
        case "Graphite": PolarL10n.string("apple_settings.accentGraphite", defaultValue: "Graphite")
        default: englishLabel
        }
    }

    private var uiFontTitle: String {
        draft.uiFont == "system" ? L10n.Common.system : "Polarity Sans"
    }

    private var reduceMotionTitle: String {
        switch draft.reduceMotion {
        case "on": PolarL10n.string("apple_settings.reduceMotionOn", defaultValue: "Always Reduce")
        case "off": PolarL10n.string("apple_settings.reduceMotionOff", defaultValue: "Full Motion")
        default: PolarL10n.string("apple_settings.reduceMotionSystem", defaultValue: "Follow iOS Setting")
        }
    }

    private var cardSizeTitle: String {
        switch draft.cardSize {
        case "small": PolarL10n.string("apple_settings.cardSizeCompact", defaultValue: "Compact")
        case "large": PolarL10n.string("apple_settings.cardSizeLarge", defaultValue: "Large")
        default: PolarL10n.string("apple_settings.cardSizeStandard", defaultValue: "Standard")
        }
    }

    private var episodeLayoutTitle: String {
        switch draft.episodeLayout {
        case "row": PolarL10n.string("apple_settings.episodeLayoutRow", defaultValue: "Row")
        case "list": PolarL10n.string("apple_settings.episodeLayoutList", defaultValue: "List")
        default: PolarL10n.string("apple_settings.episodeLayoutGrid", defaultValue: "Grid (Long Seasons)")
        }
    }

    private var ratingPositionTitle: String {
        switch draft.cardRatingPosition {
        case "below": PolarL10n.string("apple_settings.ratingPositionBelow", defaultValue: "Under Poster")
        default: PolarL10n.string("apple_settings.ratingPositionPoster", defaultValue: "On Poster")
        }
    }

    var body: some View {
        List {
            Section {
                Picker(L10n.Settings.DisplayLanguage.title, selection: Binding(
                    get: {
                        let raw = model.settings.displayLanguage.trimmingCharacters(in: .whitespacesAndNewlines)
                        return raw.isEmpty ? "" : PolarL10n.resolveCode(for: raw)
                    },
                    set: { code in
                        model.setDisplayLanguage(code)
                    }
                )) {
                    Text(L10n.Settings.DisplayLanguage.systemDefaultWithName(language: systemResolvedLanguageName))
                        .tag("")
                    ForEach(PolarInterfaceLanguage.supported) { language in
                        Text(language.nativeName)
                            .tag(language.code)
                    }
                }
                .pickerStyle(.navigationLink)
                .accessibilityIdentifier("settings.appearance.displayLanguage")
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.languageSectionHeader", defaultValue: "Language"))
            } footer: {
                VStack(alignment: .leading, spacing: 4) {
                    Text(L10n.Settings.DisplayLanguage.caption)
                    Text(L10n.Settings.DisplayLanguage.syncNote)
                }
                .font(.polar(.caption))
                .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                Picker(L10n.Settings.Section.appearance, selection: binding(\.colorScheme)) {
                    Text(PolarL10n.string("apple_settings.themeDark", defaultValue: "Dark")).tag("dark")
                    Text(PolarL10n.string("apple_settings.themeLight", defaultValue: "Light")).tag("light")
                    Text(L10n.Common.system).tag("system")
                }
                .pickerStyle(.segmented)

                LazyVGrid(columns: [GridItem(.adaptive(minimum: 64), spacing: 4)], spacing: 10) {
                    ForEach(PolarColors.accents) { item in
                        let selected = activeAccentHex.caseInsensitiveCompare(item.hex) == .orderedSame
                        let localizedLabel = localizedAccentName(item.label)
                        Button {
                            applyAccent(item.hex, debounced: false)
                        } label: {
                            VStack(spacing: 4) {
                                Circle()
                                    .fill(item.color)
                                    .frame(width: 30, height: 30)
                                    .overlay(
                                        Image(systemName: "checkmark")
                                            .font(.polar(12, weight: .bold, relativeTo: .caption))
                                            .foregroundStyle(item.foreground)
                                            .opacity(selected ? 1 : 0)
                                    )
                                    .padding(2)
                                    .overlay(
                                        Circle()
                                            .strokeBorder(PolarColors.ink, lineWidth: selected ? 2 : 0)
                                    )
                                Text(localizedLabel)
                                    .font(.polar(.caption2))
                                    .foregroundStyle(selected ? PolarColors.ink : PolarColors.inkSecondary)
                                    .lineLimit(1)
                                    .minimumScaleFactor(0.68)
                                    .allowsTightening(true)
                                    .multilineTextAlignment(.center)
                                    .frame(maxWidth: .infinity)
                            }
                            .frame(minWidth: 44, minHeight: 48)
                            .contentShape(Rectangle())
                            .accessibilityElement(children: .ignore)
                            .accessibilityLabel(localizedLabel)
                            .accessibilityAddTraits(selected ? .isSelected : [])
                        }
                        .frame(minWidth: 44, minHeight: 48)
                        .buttonStyle(.plain)
                    }
                }
                .padding(.vertical, 4)
                .sensoryFeedback(.selection, trigger: activeAccentHex)

                ColorPicker(selection: $customColor, supportsOpacity: false) {
                    HStack(spacing: 8) {
                        Text(PolarL10n.string("apple_settings.customAccentLabel", defaultValue: "Custom Accent"))
                            .foregroundStyle(PolarColors.ink)
                        if isCustomAccent {
                            Text(activeAccentHex.uppercased())
                                .font(.system(.caption, design: .monospaced))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }
                }
                .onChange(of: customColor) { _, picked in
                    guard !isSyncingColor else { return }
                    if let hex = Self.hexString(from: picked),
                       hex.caseInsensitiveCompare(activeAccentHex) != .orderedSame {
                        applyAccent(hex, debounced: true)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.themeAccentHeader", defaultValue: "Theme & accent"))
            }
            .polarGroupedRow()

            Section {
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.appFontLabel", defaultValue: "App Font"),
                    selection: binding(\.uiFont),
                    selectedTitle: uiFontTitle
                ) {
                    Text("Polarity Sans").tag("polarity")
                    Text(L10n.Common.system).tag("system")
                }
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.reduceMotionLabel", defaultValue: "Reduce Motion"),
                    selection: binding(\.reduceMotion),
                    selectedTitle: reduceMotionTitle
                ) {
                    Text(PolarL10n.string("apple_settings.reduceMotionSystem", defaultValue: "Follow iOS Setting")).tag("system")
                    Text(PolarL10n.string("apple_settings.reduceMotionOn", defaultValue: "Always Reduce")).tag("on")
                    Text(PolarL10n.string("apple_settings.reduceMotionOff", defaultValue: "Full Motion")).tag("off")
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.typographyAccessibilityHeader", defaultValue: "Typography & accessibility"))
            }
            .polarGroupedRow()

            Section {
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.posterCardSizeLabel", defaultValue: "Poster Card Size"),
                    selection: binding(\.cardSize),
                    selectedTitle: cardSizeTitle
                ) {
                    Text(PolarL10n.string("apple_settings.cardSizeCompact", defaultValue: "Compact")).tag("small")
                    Text(PolarL10n.string("apple_settings.cardSizeStandard", defaultValue: "Standard")).tag("medium")
                    Text(PolarL10n.string("apple_settings.cardSizeLarge", defaultValue: "Large")).tag("large")
                }
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.episodeLayoutLabel", defaultValue: "Episode Layout"),
                    selection: binding(\.episodeLayout),
                    selectedTitle: episodeLayoutTitle
                ) {
                    Text(PolarL10n.string("apple_settings.episodeLayoutRow", defaultValue: "Row")).tag("row")
                    Text(PolarL10n.string("apple_settings.episodeLayoutList", defaultValue: "List")).tag("list")
                    Text(PolarL10n.string("apple_settings.episodeLayoutGrid", defaultValue: "Grid (Long Seasons)")).tag("grid")
                }
                Toggle(PolarL10n.string("apple_settings.showCardTitles", defaultValue: "Show Card Titles"), isOn: Binding(
                    get: { draft.showCardTitles },
                    set: { value in
                        draft.showCardTitles = value
                        if !value {
                            draft.showCardDetails = false
                        }
                        model.saveSettings(draft)
                    }
                ))
                .tint(accent)
                Toggle(PolarL10n.string("apple_settings.showCardYearsDetails", defaultValue: "Show Card Years & Details"), isOn: Binding(
                    get: { draft.showCardTitles && draft.showCardDetails },
                    set: { value in
                        draft.showCardDetails = value
                        model.saveSettings(draft)
                    }
                ))
                .tint(accent)
                .disabled(!draft.showCardTitles)
                Toggle(PolarL10n.string("apple_settings.showCardRatings", defaultValue: "Show Card Ratings"), isOn: binding(\.showCardRatings))
                    .tint(accent)
                if draft.showCardRatings {
                    SettingsMenuPickerRow(
                        PolarL10n.string("apple_settings.ratingPositionLabel", defaultValue: "Rating Position"),
                        selection: binding(\.cardRatingPosition),
                        selectedTitle: ratingPositionTitle
                    ) {
                        Text(PolarL10n.string("apple_settings.ratingPositionPoster", defaultValue: "On Poster")).tag("poster")
                        Text(PolarL10n.string("apple_settings.ratingPositionBelow", defaultValue: "Under Poster")).tag("below")
                    }
                }
                Toggle(PolarL10n.string("apple_settings.colorCodeRatingBadges", defaultValue: "Color-Code Rating Badges"), isOn: binding(\.ratingColors))
                    .tint(accent)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.cardsLayoutHeader", defaultValue: "Cards & layout"))
            }
            .polarGroupedRow()
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .navigationTitle(L10n.Settings.Section.appearance)
        .scrollDismissesKeyboard(.interactively)
        .onAppear { syncFromModel(forceColorPicker: true) }
        .onChange(of: model.settings) { _, _ in syncFromModel(forceColorPicker: false) }
        .onDisappear { model.flushPendingSettingsWrite() }
    }

    private func syncFromModel(forceColorPicker: Bool) {
        let next = model.settings
        let resolvedChanged = next.resolvedAccentHex.caseInsensitiveCompare(draft.resolvedAccentHex) != .orderedSame
        draft = next
        if forceColorPicker || resolvedChanged {
            isSyncingColor = true
            customColor = Color(polarHex: next.resolvedAccentHex)
            isSyncingColor = false
        }
    }

    private func applyAccent(_ hex: String, debounced: Bool) {
        let normalized = hex.uppercased()
        draft.theme = "accent"
        draft.accentColor = normalized
        if !debounced {
            isSyncingColor = true
            customColor = Color(polarHex: normalized)
            isSyncingColor = false
            model.saveSettings(draft)
        } else {
            model.saveSettingsDebounced(draft)
        }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }

    private static func hexString(from color: Color) -> String? {
        let ui = UIColor(color)
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        if ui.getRed(&r, green: &g, blue: &b, alpha: &a) {
            let clamp: (CGFloat) -> Int = { Int(round(min(max($0, 0), 1) * 255)) }
            return String(format: "#%02X%02X%02X", clamp(r), clamp(g), clamp(b))
        }
        guard let srgb = CGColorSpace(name: CGColorSpace.sRGB),
              let converted = ui.cgColor.converted(to: srgb, intent: .defaultIntent, options: nil),
              let components = converted.components,
              components.count >= 3 else {
            return nil
        }
        let clamp: (CGFloat) -> Int = { Int(round(min(max($0, 0), 1) * 255)) }
        return String(format: "#%02X%02X%02X", clamp(components[0]), clamp(components[1]), clamp(components[2]))
    }
}

// MARK: - Browsing Settings

struct BrowsingSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n
    @State private var draft = PolarSettingsDocument()
    @State private var clearedNotice = false

    var body: some View {
        List {
            Section {
                Picker(PolarL10n.string("apple_settings.startPageLabel", defaultValue: "Start Page"), selection: binding(\.startPage)) {
                    Text(L10n.Nav.home).tag("home")
                    Text(L10n.Nav.movies).tag("movies")
                    Text(L10n.Nav.series).tag("series")
                    Text(L10n.Nav.anime).tag("anime")
                    Text(L10n.Nav.library).tag("library")
                    Text(L10n.Nav.discover).tag("discover")
                }
                Toggle(PolarL10n.string("apple_settings.showContinueWatching", defaultValue: "Show Continue Watching"), isOn: binding(\.showContinueWatching))
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.heroBannerAutoplay", defaultValue: "Hero Banner Autoplay"), isOn: binding(\.heroAutoplay))
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.showReleaseCalendar", defaultValue: "Show Release Calendar"), isOn: binding(\.showCalendar))
                    .tint(accent)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.homeNavigationHeader", defaultValue: "Home & navigation"))
            }
            .polarGroupedRow()

            Section {
                Toggle(PolarL10n.string("apple_settings.playTrailersOnTitlePages", defaultValue: "Play Trailers on Title Pages"), isOn: binding(\.trailerAutoplay))
                    .tint(accent)
                if draft.trailerAutoplay {
                    Toggle(PolarL10n.string("apple_settings.automaticTrailerSound", defaultValue: "Automatic Trailer Sound"), isOn: binding(\.trailerSound))
                        .tint(accent)
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.titlePagesTrailersHeader", defaultValue: "Title pages & trailers"))
            }
            .polarGroupedRow()

            Section {
                Toggle(PolarL10n.string("apple_settings.blurUnwatchedThumbs", defaultValue: "Blur Unwatched Episode Thumbnails"), isOn: binding(\.hideEpisodeThumbs))
                    .tint(accent)
                Toggle(PolarL10n.string("apple_settings.hideUnwatchedDescriptions", defaultValue: "Hide Unwatched Episode Descriptions"), isOn: binding(\.hideEpisodeDescriptions))
                    .tint(accent)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.spoilerProtectionHeader", defaultValue: "Spoiler protection"))
            } footer: {
                Text(PolarL10n.string("apple_settings.spoilerProtectionFooter", defaultValue: "Applies to unwatched episodes so plot twists stay hidden until you watch them."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                LabeledContent(L10n.Browse.recentSearches) {
                    Text(PolarL10n.shared.formatNumber(model.recentSearches.count))
                        .monospacedDigit()
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                Button(L10n.Browse.clearRecent, role: .destructive) {
                    model.clearRecentSearches()
                    clearedNotice = true
                }
                .disabled(model.recentSearches.isEmpty)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.searchHistoryHeader", defaultValue: "Search history"))
            }
            .polarGroupedRow()

            if clearedNotice {
                Section {
                    PolarNoticeCard(
                        icon: "checkmark.circle.fill",
                        message: PolarL10n.string("apple_settings.clearedRecentSearchesNotice", defaultValue: "Cleared recent searches."),
                        tint: PolarColors.good
                    )
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(L10n.Settings.Section.browsing)
        .scrollDismissesKeyboard(.interactively)
        .onAppear { draft = model.settings }
        .onChange(of: model.settings) { _, updated in draft = updated }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Controller & Gamepad Settings

struct ControllerSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarL10n) private var polarL10n
    @Environment(\.polarAccent) private var accent
    @State private var connectedControllers: [ControllerSnapshot] = []
    @State private var detectedAutoGlyphStyle = GameControllerMonitor.detectedGlyphStyle

    @AppStorage("polarity.prefs.controllerAlerts") private var controllerAlerts = true
    @AppStorage("polarity.prefs.padLabels") private var padLabels = "auto"
    @AppStorage("polarity.prefs.padHints") private var padHints = true
    @AppStorage("polarity.prefs.padStick") private var padStick = true
    @AppStorage("polarity.prefs.padStickSensitivity") private var padStickSensitivity = "normal"
    @AppStorage("polarity.prefs.padRepeat") private var padRepeat = "normal"

    private var effectivePadLabels: String {
        switch padLabels {
        case "playstation", "nintendo", "xbox":
            return padLabels
        default:
            return detectedAutoGlyphStyle
        }
    }

    private var padLabelsTitle: String {
        switch padLabels {
        case "xbox": "Xbox"
        case "playstation": "PlayStation"
        case "nintendo": "Nintendo"
        default: PolarL10n.string("apple_settings.matchControllerOption", defaultValue: "Match Controller")
        }
    }

    private var padRepeatTitle: String {
        switch padRepeat {
        case "slow": PolarL10n.string("apple_settings.speedSlow", defaultValue: "Slow")
        case "fast": PolarL10n.string("apple_settings.speedFast", defaultValue: "Fast")
        default: PolarL10n.string("apple_settings.speedNormalOption", defaultValue: "Normal")
        }
    }

    private var padStickSensitivityTitle: String {
        switch padStickSensitivity {
        case "low": PolarL10n.string("apple_settings.sensitivityLow", defaultValue: "Low (Tilt Further)")
        case "high": PolarL10n.string("apple_settings.sensitivityHigh", defaultValue: "High (Light Touch)")
        default: PolarL10n.string("apple_settings.speedNormalOption", defaultValue: "Normal")
        }
    }

    private struct ControllerSnapshot: Identifiable, Equatable {
        let id: String
        let name: String
        let category: String
        let batteryLevel: Float?
    }

    var body: some View {
        List {
            Section {
                if connectedControllers.isEmpty {
                    PolarNoticeCard(
                        icon: "gamecontroller",
                        title: PolarL10n.string("apple_settings.noControllerConnectedTitle", defaultValue: "No Controller Connected"),
                        message: PolarL10n.string("apple_settings.noControllerConnectedMessage", defaultValue: "Pair an Xbox, PlayStation DualSense, Switch Pro, or MFi controller in iOS Bluetooth Settings.")
                    )
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                } else {
                    ForEach(connectedControllers) { pad in
                        HStack(spacing: 12) {
                            PolarMonochromeIconTile("gamecontroller.fill", tint: PolarColors.good)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(pad.name)
                                    .font(.polar(.subheadline, weight: .semibold))
                                    .foregroundStyle(PolarColors.ink)
                                Text(pad.category)
                                    .font(.polar(.caption))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                            Spacer()
                            if let level = pad.batteryLevel, level >= 0 {
                                Label(
                                    PolarL10n.format("apple_settings.batteryPercent", defaultValue: "%1$lld%%", Int64(round(level * 100))),
                                    systemImage: "battery.75"
                                )
                                    .font(.polar(.caption).monospacedDigit())
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                        }
                        .padding(.vertical, 2)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.connectedControllersHeader", defaultValue: "Connected controllers"))
            }
            .polarGroupedRow()

            Section {
                Toggle(PolarL10n.string("apple_settings.connectionNoticesToggle", defaultValue: "Connection Notices"), isOn: $controllerAlerts)
                    .tint(accent)
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.buttonLabelsLabel", defaultValue: "Button Labels"),
                    selection: $padLabels,
                    selectedTitle: padLabelsTitle
                ) {
                    Text(PolarL10n.string("apple_settings.matchControllerOption", defaultValue: "Match Controller")).tag("auto")
                    Text("Xbox").tag("xbox")
                    Text("PlayStation").tag("playstation")
                    Text("Nintendo").tag("nintendo")
                }
                Toggle(PolarL10n.string("apple_settings.showButtonHintsToggle", defaultValue: "Show Button Hints"), isOn: $padHints)
                    .tint(accent)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.preferencesHeader", defaultValue: "Preferences"))
            }
            .polarGroupedRow()

            Section {
                SettingsMenuPickerRow(
                    PolarL10n.string("apple_settings.repeatSpeedLabel", defaultValue: "Repeat Speed"),
                    selection: $padRepeat,
                    selectedTitle: padRepeatTitle
                ) {
                    Text(PolarL10n.string("apple_settings.speedSlow", defaultValue: "Slow")).tag("slow")
                    Text(PolarL10n.string("apple_settings.speedNormalOption", defaultValue: "Normal")).tag("normal")
                    Text(PolarL10n.string("apple_settings.speedFast", defaultValue: "Fast")).tag("fast")
                }
                Toggle(PolarL10n.string("apple_settings.moveWithLeftStickToggle", defaultValue: "Move with Left Stick"), isOn: $padStick)
                    .tint(accent)
                if padStick {
                    SettingsMenuPickerRow(
                        PolarL10n.string("apple_settings.stickSensitivityLabel", defaultValue: "Stick Sensitivity"),
                        selection: $padStickSensitivity,
                        selectedTitle: padStickSensitivityTitle
                    ) {
                        Text(PolarL10n.string("apple_settings.sensitivityLow", defaultValue: "Low (Tilt Further)")).tag("low")
                        Text(PolarL10n.string("apple_settings.speedNormalOption", defaultValue: "Normal")).tag("normal")
                        Text(PolarL10n.string("apple_settings.sensitivityHigh", defaultValue: "High (Light Touch)")).tag("high")
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.dpadAnalogStickHeader", defaultValue: "D-Pad & analog stick"))
            }
            .polarGroupedRow()

            Section {
                bindingRow(action: PolarL10n.string("apple_settings.bindingPlayPause", defaultValue: "Play / Pause"), button: primaryPlayButton)
                bindingRow(action: PolarL10n.string("apple_settings.bindingClosePlayer", defaultValue: "Close Player"), button: primaryBackButton)
                bindingRow(action: L10n.Player.skipIntro, button: skipIntroButton)
                bindingRow(action: L10n.Player.Tracks.tracks, button: tracksButton)
                bindingRow(action: L10n.Player.nextEpisode, button: nextEpisodeButton)
                bindingRow(
                    action: PolarL10n.format("apple_settings.bindingSeekBackward", defaultValue: "Seek Backward (%1$llds)", Int64(model.settings.seekStep)),
                    button: seekBackButtons
                )
                bindingRow(
                    action: PolarL10n.format("apple_settings.bindingSeekForward", defaultValue: "Seek Forward (%1$llds)", Int64(model.settings.seekStep)),
                    button: seekForwardButtons
                )
                bindingRow(
                    action: PolarL10n.string("apple_settings.bindingVolumeUpDown", defaultValue: "Volume Up / Down"),
                    button: PolarL10n.string("apple_settings.bindingDpadUpDown", defaultValue: "D-Pad Up / Down")
                )
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.playerControlsHeader", defaultValue: "Player controls"))
            } footer: {
                Text(PolarL10n.string("apple_settings.controllerSeekFooter", defaultValue: "Seek step matches Settings → Playback → Double-Tap Seek."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(PolarL10n.string("apple_settings.controllerAndGamepadTitle", defaultValue: "Controller & Gamepad"))
        .onAppear { refreshControllers() }
        .onReceive(NotificationCenter.default.publisher(for: .GCControllerDidConnect)) { _ in
            refreshControllers()
        }
        .onReceive(NotificationCenter.default.publisher(for: .GCControllerDidDisconnect)) { _ in
            refreshControllers()
        }
    }

    private func bindingRow(action: String, button: String) -> some View {
        LabeledContent(action) {
            Text(button)
                .font(.polar(.caption, weight: .semibold))
                .foregroundStyle(PolarColors.inkSecondary)
        }
    }

    private var primaryPlayButton: String {
        switch effectivePadLabels {
        case "playstation": PolarL10n.string("apple_settings.padPlayPlaystation", defaultValue: "Cross (×) / Options")
        case "nintendo": PolarL10n.string("apple_settings.padPlayNintendo", defaultValue: "B / Plus (+)")
        default: PolarL10n.string("apple_settings.padPlayDefault", defaultValue: "A / Menu")
        }
    }

    private var primaryBackButton: String {
        switch effectivePadLabels {
        case "playstation": PolarL10n.string("apple_settings.padBackPlaystation", defaultValue: "Circle (○)")
        case "nintendo": "A"
        default: "B"
        }
    }

    private var skipIntroButton: String {
        switch effectivePadLabels {
        case "playstation": PolarL10n.string("apple_settings.padSkipIntroPlaystation", defaultValue: "Square (□)")
        case "nintendo": "Y"
        default: "X"
        }
    }

    private var tracksButton: String {
        switch effectivePadLabels {
        case "playstation": PolarL10n.string("apple_settings.padTracksPlaystation", defaultValue: "Triangle (△)")
        case "nintendo": "X"
        default: "Y"
        }
    }

    private var nextEpisodeButton: String {
        switch effectivePadLabels {
        case "playstation": "R2"
        case "nintendo": "ZR"
        default: "RT"
        }
    }

    private var seekBackButtons: String {
        switch effectivePadLabels {
        case "playstation": PolarL10n.string("apple_settings.padSeekBackPlaystation", defaultValue: "L1 / D-Pad Left")
        case "nintendo": PolarL10n.string("apple_settings.padSeekBackNintendo", defaultValue: "L / D-Pad Left")
        default: PolarL10n.string("apple_settings.padSeekBackDefault", defaultValue: "LB / D-Pad Left")
        }
    }

    private var seekForwardButtons: String {
        switch effectivePadLabels {
        case "playstation": PolarL10n.string("apple_settings.padSeekForwardPlaystation", defaultValue: "R1 / D-Pad Right")
        case "nintendo": PolarL10n.string("apple_settings.padSeekForwardNintendo", defaultValue: "R / D-Pad Right")
        default: PolarL10n.string("apple_settings.padSeekForwardDefault", defaultValue: "RB / D-Pad Right")
        }
    }

    private func refreshControllers() {
        detectedAutoGlyphStyle = GameControllerMonitor.detectedGlyphStyle
        connectedControllers = GCController.controllers().enumerated().map { idx, c in
            ControllerSnapshot(
                id: "\(idx)-\(c.vendorName ?? "pad")",
                name: c.vendorName ?? PolarL10n.string("apple_settings.gameControllerFallback", defaultValue: "Game Controller"),
                category: c.productCategory,
                batteryLevel: c.battery?.batteryLevel
            )
        }
    }
}

// MARK: - Advanced Settings (Video Defaults, Storage Breakdown, Redacted Log Export & Reset)

/// Lazy `Transferable` payload so `ShareLink` computes `redactedSupportDetails()` strictly on tap
/// rather than on every SwiftUI `body` render.
private struct RedactedDiagnosticsExport: Transferable, Sendable {
    let generate: @MainActor @Sendable () -> String

    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(exportedContentType: .plainText) { item in
            let text = await item.generate()
            return Data(text.utf8)
        }
        .suggestedFileName("polarity-diagnostics-redacted.txt")
    }
}

struct AdvancedSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n
    @State private var diagnostics: SmokeDiagnostics
    @State private var metadataCacheBytes: UInt64 = 0
    @State private var artworkCacheBytes: UInt64 = 0
    @State private var clearing = false
    @State private var confirmingClearCache = false
    @State private var confirmingResetSettings = false
    @State private var showingRedactedReport = false
    @State private var redactedReportText = ""
    @State private var copyFeedbackNonce = 0
    @State private var notice: String?
    @State private var isSyncingTune = false

    @AppStorage("polarity.prefs.hwdec") private var hwdec = true
    @AppStorage("polarity.prefs.deband") private var deband = "off"
    @AppStorage("polarity.prefs.buffer") private var bufferSize = "normal"
    @AppStorage("polarity.prefs.hdrOutput") private var hdrOutput = "auto"

    init(model: AppModel) {
        self.model = model
        _diagnostics = State(initialValue: SmokeDiagnostics(client: model.client))
    }

    private var downloadsBytes: UInt64 {
        model.downloadsStorage?.usedBytes ?? 0
    }

    private var totalCacheBytes: UInt64 {
        metadataCacheBytes &+ artworkCacheBytes
    }

    private var totalStorageBytes: UInt64 {
        totalCacheBytes &+ downloadsBytes
    }

    private var downloadsSummaryText: String {
        let sizeText = Self.formatBytes(downloadsBytes)
        guard let storage = model.downloadsStorage else { return sizeText }
        let totalCount = Int(storage.completedCount + storage.activeCount)
        if totalCount == 0 { return sizeText }
        return PolarL10n.format(
            "apple_settings.downloadsStorageSummary",
            defaultValue: totalCount == 1 ? "%1$@ (%2$lld item)" : "%1$@ (%2$lld items)",
            sizeText,
            Int64(totalCount)
        )
    }

    private var lazyDiagnosticsExport: RedactedDiagnosticsExport {
        let appModel = model
        return RedactedDiagnosticsExport { [weak appModel] in
            appModel?.redactedSupportDetails() ?? PolarL10n.string("apple_settings.coreUnavailable", defaultValue: "Polarity core is unavailable.")
        }
    }

    var body: some View {
        List {
            if let notice {
                Section {
                    PolarNoticeCard(
                        icon: "checkmark.circle.fill",
                        message: notice,
                        tint: PolarColors.good
                    )
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            }

            Section {
                LabeledContent(PolarL10n.string("apple_settings.videoEngineLabel", defaultValue: "Video Engine"), value: LibmpvProbe.probe().summary)
                Toggle(PolarL10n.string("apple_settings.hardwareDecodingToggle", defaultValue: "Hardware Decoding"), isOn: $hwdec)
                    .tint(accent)
                Picker(PolarL10n.string("apple_settings.smoothColorBandingLabel", defaultValue: "Smooth Color Banding"), selection: $deband) {
                    Text(L10n.Common.off).tag("off")
                    Text(PolarL10n.string("apple_settings.autoSummary", defaultValue: "Auto")).tag("auto")
                    Text(L10n.Common.on).tag("on")
                }
                Picker(PolarL10n.string("apple_settings.hdrOutputLabel", defaultValue: "HDR Output"), selection: $hdrOutput) {
                    Text(PolarL10n.string("apple_settings.automaticOption", defaultValue: "Automatic")).tag("auto")
                    Text(PolarL10n.string("apple_settings.hdrOnScreenOption", defaultValue: "HDR on Screen")).tag("screen")
                    Text(PolarL10n.string("apple_settings.convertToSdrOption", defaultValue: "Convert to SDR")).tag("sdr")
                }
                Picker(PolarL10n.string("apple_settings.readAheadBufferLabel", defaultValue: "Read-Ahead Buffer"), selection: $bufferSize) {
                    Text(PolarL10n.string("apple_settings.bufferSmall", defaultValue: "Small (30s)")).tag("small")
                    Text(PolarL10n.string("apple_settings.bufferNormal", defaultValue: "Normal (90s)")).tag("normal")
                    Text(PolarL10n.string("apple_settings.bufferLarge", defaultValue: "Large (5 min)")).tag("large")
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.videoEngineHeader", defaultValue: "Video engine (libmpv)"))
            } footer: {
                Text(PolarL10n.string("apple_settings.hardwareDecodingFooter", defaultValue: "Turn off Hardware Decoding only if a specific stream shows green or glitchy frames."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                LabeledContent(PolarL10n.string("apple_settings.metadataCatalogCacheLabel", defaultValue: "Metadata & Catalog Cache")) {
                    Text(Self.formatBytes(metadataCacheBytes))
                        .font(.polar(.subheadline).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                LabeledContent(PolarL10n.string("apple_settings.artworkUrlCacheLabel", defaultValue: "Artwork & URL Cache")) {
                    Text(Self.formatBytes(artworkCacheBytes))
                        .font(.polar(.subheadline).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                LabeledContent(PolarL10n.string("apple_settings.offlineDownloadsLabel", defaultValue: "Offline Downloads")) {
                    Text(downloadsSummaryText)
                        .font(.polar(.subheadline).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                LabeledContent(PolarL10n.string("apple_settings.totalAppStorageLabel", defaultValue: "Total App Storage")) {
                    Text(Self.formatBytes(totalStorageBytes))
                        .font(.polar(.subheadline, weight: .semibold).monospacedDigit())
                        .foregroundStyle(PolarColors.ink)
                }
                Button(role: .destructive) {
                    confirmingClearCache = true
                } label: {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("trash", tint: totalCacheBytes == 0 ? PolarColors.inkTertiary : PolarColors.danger)
                        Text(PolarL10n.string("apple_settings.clearCacheAction", defaultValue: "Clear Cache"))
                            .font(.polar(.body, weight: .medium))
                            .foregroundStyle(totalCacheBytes == 0 ? PolarColors.inkTertiary : PolarColors.danger)
                        Spacer()
                        if clearing {
                            PolarSpinner(controlSize: .small)
                        } else if totalCacheBytes > 0 {
                            Text(Self.formatBytes(totalCacheBytes))
                                .font(.polar(.caption).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }
                }
                .disabled(clearing || totalCacheBytes == 0)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.storageCacheHeader", defaultValue: "Storage & cache"))
            } footer: {
                Text(PolarL10n.string("apple_settings.clearCacheFooter", defaultValue: "Clears temporary artwork, URL, and catalog caches. Your library, watch progress, accounts, and offline downloads are never removed."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                Button {
                    let report = model.redactedSupportDetails()
                    UIPasteboard.general.string = report
                    copyFeedbackNonce += 1
                    notice = PolarL10n.string("apple_settings.diagnosticsCopiedNotice", defaultValue: "Redacted diagnostics copied to clipboard.")
                } label: {
                    SettingsRowLabel(
                        title: PolarL10n.string("apple_settings.copyRedactedSupportDetails", defaultValue: "Copy Redacted Support Details"),
                        systemImage: "doc.on.doc"
                    )
                }

                ShareLink(
                    item: lazyDiagnosticsExport,
                    preview: SharePreview(PolarL10n.string("apple_settings.redactedDiagnosticsShareTitle", defaultValue: "Polarity Diagnostics (Redacted)"))
                ) {
                    SettingsRowLabel(
                        title: PolarL10n.string("apple_settings.exportRedactedDiagnostics", defaultValue: "Export Redacted Diagnostics"),
                        systemImage: "square.and.arrow.up"
                    )
                }

                Button {
                    redactedReportText = model.redactedSupportDetails()
                    showingRedactedReport = true
                } label: {
                    SettingsRowLabel(
                        title: PolarL10n.string("apple_settings.previewRedactedReport", defaultValue: "Preview Redacted Report"),
                        systemImage: "doc.text.magnifyingglass"
                    )
                }

                NavigationLink(destination: SmokeView(diagnostics: diagnostics)) {
                    SettingsRowLabel(
                        title: PolarL10n.string("apple_settings.corePlayerDiagnostics", defaultValue: "Core & Player Diagnostics"),
                        systemImage: "cpu"
                    )
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.diagnosticsHeader", defaultValue: "Diagnostics"))
            } footer: {
                Text(PolarL10n.string("apple_settings.diagnosticsFooter", defaultValue: "Exported details are strictly redacted: API keys, tokens, add-on URLs, emails, and private paths are never included."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            Section {
                Button(role: .destructive) {
                    confirmingResetSettings = true
                } label: {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("arrow.counterclockwise", tint: PolarColors.danger)
                        Text(L10n.Settings.resetAll)
                            .font(.polar(.body, weight: .medium))
                            .foregroundStyle(PolarColors.danger)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(L10n.Common.reset)
            } footer: {
                Text(PolarL10n.string("apple_settings.resetSettingsFooter", defaultValue: "Restores playback, subtitles, sources, appearance, and browsing preferences to defaults. Your library, watch history, profiles, add-ons, downloads, and API keys stay intact."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle(L10n.Settings.Section.advanced)
        .sensoryFeedback(.success, trigger: copyFeedbackNonce)
        .onAppear {
            diagnostics.bind(client: model.client)
            syncVideoFromPlayerTune()
        }
        .task {
            await refreshStorageStats()
        }
        .onChange(of: hwdec) { _, _ in syncVideoToPlayerTune() }
        .onChange(of: deband) { _, _ in syncVideoToPlayerTune() }
        .onChange(of: bufferSize) { _, _ in syncVideoToPlayerTune() }
        .onChange(of: hdrOutput) { _, _ in syncVideoToPlayerTune() }
        .confirmationDialog(
            PolarL10n.string("apple_settings.clearCacheConfirmTitle", defaultValue: "Clear Cache?"),
            isPresented: $confirmingClearCache,
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_settings.clearCacheAction", defaultValue: "Clear Cache"), role: .destructive) {
                Task { await clearCache() }
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        } message: {
            Text(PolarL10n.string("apple_settings.clearCacheConfirmMessage", defaultValue: "Temporary artwork, URL, and catalog caches will be cleared and re-fetched as needed."))
        }
        .confirmationDialog(
            PolarL10n.string("apple_settings.resetAllSettingsConfirmTitle", defaultValue: "Reset All Settings?"),
            isPresented: $confirmingResetSettings,
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_settings.resetSettingsToDefaultsAction", defaultValue: "Reset Settings to Defaults"), role: .destructive) {
                resetAllSettings()
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        } message: {
            Text(PolarL10n.string("apple_settings.resetAllSettingsConfirmMessage", defaultValue: "Your library, watch history, profiles, add-ons, downloads, and Keychain API keys stay as they are."))
        }
        .sheet(isPresented: $showingRedactedReport) {
            NavigationStack {
                ScrollView {
                    Text(redactedReportText)
                        .font(.system(.caption, design: .monospaced))
                        .foregroundStyle(PolarColors.ink)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding()
                }
                .background(PolarColors.canvas.ignoresSafeArea())
                .navigationTitle(PolarL10n.string("apple_settings.redactedDiagnosticsTitle", defaultValue: "Redacted Diagnostics"))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button(L10n.Common.copy) {
                            UIPasteboard.general.string = redactedReportText
                            notice = PolarL10n.string("apple_settings.diagnosticsCopiedNotice", defaultValue: "Redacted diagnostics copied to clipboard.")
                        }
                        .foregroundStyle(PolarColors.ink)
                    }
                    ToolbarItem(placement: .topBarTrailing) {
                        Button(L10n.Common.done) { showingRedactedReport = false }
                            .foregroundStyle(PolarColors.ink)
                    }
                }
            }
            .polarPreferences(model.appearancePreferences)
            .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
            .tint(PolarColors.ink)
        }
    }

    private func refreshStorageStats() async {
        metadataCacheBytes = model.cacheSizeBytes()
        let urlCacheUsage = UInt64(max(0, URLCache.shared.currentDiskUsage))
        let diskArtworkBytes = await Task.detached(priority: .utility) {
            Self.measureArtworkAndURLCacheBytes(fallbackURLCacheBytes: urlCacheUsage)
        }.value
        guard !Task.isCancelled else { return }
        artworkCacheBytes = diskArtworkBytes
    }

    private func clearCache() async {
        clearing = true
        let beforeTotal = totalCacheBytes
        let rustFreed = await model.clearAllCaches()
        await refreshStorageStats()
        let afterTotal = totalCacheBytes
        let reclaimed = max(rustFreed, beforeTotal > afterTotal ? beforeTotal - afterTotal : 0)
        notice = PolarL10n.format("apple_settings.clearedCacheReclaimedNotice", defaultValue: "Cleared cache (%1$@ reclaimed).", Self.formatBytes(reclaimed))
        clearing = false
    }

    private func syncVideoFromPlayerTune() {
        guard UserDefaults.standard.dictionary(forKey: "polarity.player.tune.v1") != nil else { return }
        isSyncingTune = true
        let synced = PolarSettingsDocument.syncVideoPreferencesFromTune()
        if hwdec != synced.hwdec { hwdec = synced.hwdec }
        if deband != synced.deband { deband = synced.deband }
        if bufferSize != synced.bufferSize { bufferSize = synced.bufferSize }
        if hdrOutput != synced.hdrOutput { hdrOutput = synced.hdrOutput }
        Task { @MainActor in
            isSyncingTune = false
        }
    }

    private func syncVideoToPlayerTune() {
        guard !isSyncingTune else { return }
        PolarSettingsDocument.syncVideoPreferencesToTune(
            hwdec: hwdec,
            deband: deband,
            bufferSize: bufferSize,
            hdrOutput: hdrOutput
        )
    }

    private func resetAllSettings() {
        model.resetSettings(keepSecrets: true)
        let defaults = UserDefaults.standard
        let keysToClear = [
            "polarity.player.tune.v1",
            "polarity.prefs.subtitleDelay",
            "polarity.prefs.dialogueBoost",
            "polarity.prefs.volumeLeveling",
            "polarity.prefs.drcProfile",
            "polarity.prefs.hwdec",
            "polarity.prefs.deband",
            "polarity.prefs.buffer",
            "polarity.prefs.hdrOutput",
            "polarity.prefs.animeTitles",
            "polarity.prefs.animeScoreFormat",
            "polarity.prefs.animeCardCountdown",
            "polarity.prefs.animeSkipFiller",
            "polarity.prefs.animeHideRecaps",
            "polarity.prefs.animeNo4k",
            "polarity.prefs.animeSpoilerTags",
            "polarity.prefs.matureContent",
            "polar.episodeRatingsView",
            "polar.episodeRatingsAxis",
            "polarity.playlists.viewMode",
            "polarity.playlistDetail.viewMode",
            "polarity.prefs.controllerAlerts",
            "polarity.prefs.padLabels",
            "polarity.prefs.padHints",
            "polarity.prefs.padStick",
            "polarity.prefs.padStickSensitivity",
            "polarity.prefs.padRepeat",
            "polarity.prefs.autoScrobble",
            "polarity.prefs.askRating",
            "polarity.notifications.seasons.v1",
            "polarity.notifications.scope.v1",
            "polarity.notifications.pacing.v1",
        ]
        for key in keysToClear {
            defaults.removeObject(forKey: key)
        }
        model.chooseProfileOnLaunch = false
        model.notifications.episodesEnabled = true
        model.notifications.downloadsEnabled = true
        model.notifications.syncPreferencesFromDefaults()
        if let client = model.client {
            Task {
                await model.notifications.refreshUpcomingSchedule(using: client)
            }
        }
        isSyncingTune = true
        hwdec = true
        deband = "off"
        bufferSize = "normal"
        hdrOutput = "auto"
        Task { @MainActor in
            isSyncingTune = false
        }
        notice = PolarL10n.string("apple_settings.allSettingsRestoredNotice", defaultValue: "All settings restored to defaults.")
    }

    private static func formatBytes(_ bytes: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(min(bytes, UInt64(Int64.max))), countStyle: .file)
    }

    /// Measures image/URL caches inside `Library/Caches` excluding Rust's `Polarity/` cache directory
    /// so metadata cache and artwork/URL cache are never double-counted.
    private nonisolated static func measureArtworkAndURLCacheBytes(fallbackURLCacheBytes: UInt64) -> UInt64 {
        let fm = FileManager.default
        guard let cachesDir = fm.urls(for: .cachesDirectory, in: .userDomainMask).first,
              let entries = try? fm.contentsOfDirectory(at: cachesDir, includingPropertiesForKeys: [.isDirectoryKey, .fileSizeKey], options: [.skipsHiddenFiles]) else {
            return fallbackURLCacheBytes
        }

        var total: UInt64 = 0
        for entry in entries {
            // Skip Rust's metadata cache directory (`Library/Caches/Polarity`), already reported by `model.cacheSizeBytes()`.
            if entry.lastPathComponent == "Polarity" {
                continue
            }
            if let values = try? entry.resourceValues(forKeys: [.isDirectoryKey, .fileSizeKey]) {
                if values.isDirectory == true {
                    if let enumerator = fm.enumerator(
                        at: entry,
                        includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey],
                        options: [.skipsHiddenFiles]
                    ) {
                        for case let fileURL as URL in enumerator {
                            if let fv = try? fileURL.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
                               fv.isRegularFile == true,
                               let size = fv.fileSize, size > 0 {
                                total &+= UInt64(size)
                            }
                        }
                    }
                } else if let size = values.fileSize, size > 0 {
                    total &+= UInt64(size)
                }
            }
        }
        return max(total, fallbackURLCacheBytes)
    }
}

// MARK: - About & Credits (Licensing per docs/licensing.md)

struct BundledLicenseDocument: Identifiable, Hashable {
    let id: String
    let title: String
    let content: String
}

struct AboutCreditsView: View {
    var appearancePreferences: PolarAppearancePreferences = PolarAppearancePreferences()
    @Environment(\.colorScheme) private var activeColorScheme
    @Environment(\.polarL10n) private var polarL10n

    private let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.25.0"
    private let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
    @State private var bundledLicenses: [BundledLicenseDocument] = []
    @State private var selectedLicense: BundledLicenseDocument?

    private let privacyURL = URL(string: "https://github.com/unzoid/polarity/blob/master/PRIVACY.md")
    private let termsURL = URL(string: "https://github.com/unzoid/polarity/blob/master/TERMS.md")
    private let releasesURL = URL(string: "https://github.com/unzoid/polarity/releases")

    private var dataCredits: [(name: String, url: String?, use: String)] {
        [
            ("TMDB", "https://www.themoviedb.org", PolarL10n.string("apple_settings.creditTmdb", defaultValue: "Catalogs, search, details, episodes, images, and trailers with your TMDB key. This application uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.")),
            ("Cinemeta (Stremio)", "https://www.stremio.com", PolarL10n.string("apple_settings.creditCinemeta", defaultValue: "Catalogs and details without a TMDB key, and artwork.")),
            ("IMDb", "https://www.imdb.com", PolarL10n.string("apple_settings.creditImdb", defaultValue: "Title IDs, trailers, and cast photos.")),
            ("AniList", "https://anilist.co", PolarL10n.string("apple_settings.creditAnilist", defaultValue: "Anime catalogs, details, and seasons.")),
            ("Fribb/anime-lists & ani.zip", "https://github.com/Fribb/anime-lists", PolarL10n.string("apple_settings.creditFribb", defaultValue: "Cross-service anime ID mapping and episode metadata.")),
            ("TheTVDB", "https://thetvdb.com", PolarL10n.string("apple_settings.creditTvdb", defaultValue: "Anime episode titles, stills, and artwork via ani.zip.")),
            ("MyAnimeList & Jikan", "https://myanimelist.net", PolarL10n.string("apple_settings.creditMalJikan", defaultValue: "Anime lists (when linked, uses the MyAnimeList API) and filler/recap metadata.")),
            ("Trakt", "https://trakt.tv", PolarL10n.string("apple_settings.creditTrakt", defaultValue: "History, watchlist, scrobbling, and ratings when linked. Polarity is not endorsed or certified by Trakt.")),
            ("Simkl", "https://simkl.com", PolarL10n.string("apple_settings.creditSimkl", defaultValue: "Lists, history, scrobbling, and ratings when linked. The Simkl mark is a trademark of Simkl, shown unchanged from the file its API rules provide (api.simkl.org/api-rules); Polarity is not endorsed by Simkl.")),
            ("Anime Filler List", "https://www.animefillerlist.com", PolarL10n.string("apple_settings.creditAnimeFillerList", defaultValue: "Filler episodes when Jikan has none.")),
            ("AniSkip & IntroDB", "https://introdb.app", PolarL10n.string("apple_settings.creditAniskipIntrodb", defaultValue: "Opening, ending, intro, recap, and credits skip timestamps.")),
            ("MDBList & OMDb", "https://mdblist.com", PolarL10n.string("apple_settings.creditMdblistOmdb", defaultValue: "Multi-source ratings and awards with your API keys.")),
            ("Seekr", "https://seekr.tv", PolarL10n.string("apple_settings.creditSeekr", defaultValue: "Seek preview thumbnails with your Seekr key.")),
            ("OpenSubtitles", "https://www.opensubtitles.com", PolarL10n.string("apple_settings.creditOpenSubtitles", defaultValue: "Public subtitle search.")),
            ("Wikidata & static-retrieval-mrl-en-v1", "https://www.wikidata.org", PolarL10n.string("apple_settings.creditWikidata", defaultValue: "CC0 title metadata and Apache-2.0 embeddings powering local offline natural-language search.")),
        ]
    }

    private func displayTitle(for doc: BundledLicenseDocument) -> String {
        switch doc.id {
        case "root-license": PolarL10n.string("apple_settings.licenseDocPolarityMit", defaultValue: "Polarity License (MIT)")
        case "root-notice": PolarL10n.string("apple_settings.licenseDocThirdPartyNotices", defaultValue: "Third-Party Notices")
        case "font-PolaritySans-OFL": PolarL10n.string("apple_settings.licenseDocPolaritySansOfl", defaultValue: "Polarity Sans (SIL OFL 1.1)")
        case "font-PolaritySans-FONTLOG": PolarL10n.string("apple_settings.licenseDocPolaritySansFontlog", defaultValue: "Polarity Sans Font Log")
        case "font-OpenDyslexic-OFL": PolarL10n.string("apple_settings.licenseDocOpenDyslexicOfl", defaultValue: "OpenDyslexic (SIL OFL 1.1)")
        default: doc.title
        }
    }

    var body: some View {
        List {
            Section {
                aboutBrandHero
                    .listRowInsets(EdgeInsets())
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
            }

            Section {
                if let privacyURL {
                    Link(destination: privacyURL) {
                        HStack {
                            SettingsRowLabel(title: PolarL10n.string("apple_settings.privacyPolicyLink", defaultValue: "Privacy Policy"), systemImage: "hand.raised")
                            Spacer()
                            Image(systemName: "arrow.up.right")
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.inkTertiary)
                        }
                    }
                    .foregroundStyle(PolarColors.ink)
                }
                if let termsURL {
                    Link(destination: termsURL) {
                        HStack {
                            SettingsRowLabel(title: PolarL10n.string("apple_settings.termsOfUseLink", defaultValue: "Terms of Use"), systemImage: "doc.plaintext")
                            Spacer()
                            Image(systemName: "arrow.up.right")
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.inkTertiary)
                        }
                    }
                    .foregroundStyle(PolarColors.ink)
                }
                if let releasesURL {
                    Link(destination: releasesURL) {
                        HStack {
                            SettingsRowLabel(title: PolarL10n.string("apple_settings.releaseNotesLink", defaultValue: "Release Notes"), systemImage: "sparkles.rectangle.stack")
                            Spacer()
                            Image(systemName: "arrow.up.right")
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.inkTertiary)
                        }
                    }
                    .foregroundStyle(PolarColors.ink)
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.legalReleaseNotesHeader", defaultValue: "Legal & release notes"))
            }
            .polarGroupedRow()

            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Text(PolarL10n.string("apple_settings.licensePolarityMit", defaultValue: "Polarity — MIT License"))
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                    Text(PolarL10n.string("apple_settings.licenseUniffiMpl", defaultValue: "UniFFI Rust/Swift Bindings — Mozilla Public License 2.0 (MPL-2.0)"))
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                    Text(PolarL10n.string("apple_settings.licenseFontsOfl", defaultValue: "Polarity Sans & OpenDyslexic Fonts — SIL Open Font License 1.1 (OFL-1.1)"))
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                    Text(
                        PolarL10n.format(
                            "apple_settings.licenseMpvLgpl",
                            defaultValue: "libmpv, FFmpeg, libplacebo & FriBidi — GNU LGPLv2.1 or later (linked dynamically as separate frameworks so each may be relinked from the published source archive Sources-Polarity-%1$@-iOS-mpv.tar.xz). Static permissive components: dav1d (BSD-2-Clause), libass (ISC), FreeType (FTL), HarfBuzz (MIT).",
                            version
                        )
                    )
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                .padding(.vertical, 4)

                if bundledLicenses.isEmpty {
                    Text(PolarL10n.string("apple_settings.bundledLicensesFallback", defaultValue: "Bundled license notices are included in release builds."))
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                } else {
                    ForEach(bundledLicenses) { doc in
                        Button {
                            selectedLicense = doc
                        } label: {
                            HStack(spacing: 12) {
                                PolarMonochromeIconTile("doc.text")
                                Text(displayTitle(for: doc))
                                    .font(.polar(.subheadline, weight: .medium))
                                    .foregroundStyle(PolarColors.ink)
                                Spacer()
                                Image(systemName: "chevron.forward")
                                    .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                        }
                        .foregroundStyle(PolarColors.ink)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.openSourceLicensesHeader", defaultValue: "Open-source licenses & LGPL notice"))
            }
            .polarGroupedRow()

            Section {
                ForEach(dataCredits, id: \.name) { credit in
                    VStack(alignment: .leading, spacing: 4) {
                        HStack {
                            Text(credit.name)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                            Spacer()
                            if let urlStr = credit.url, let url = URL(string: urlStr) {
                                Link(destination: url) {
                                    HStack(spacing: 3) {
                                        Text(PolarL10n.string("apple_settings.siteLinkLabel", defaultValue: "Site"))
                                        Image(systemName: "arrow.up.right")
                                            .font(.polar(10, weight: .semibold, relativeTo: .caption2))
                                    }
                                    .font(.polar(.caption, weight: .medium))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                }
                            }
                        }
                        Text(credit.use)
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                    .padding(.vertical, 2)
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.dataSourcesCreditsHeader", defaultValue: "Data sources & third-party credits"))
            } footer: {
                Text(PolarL10n.string("apple_settings.tmdbDisclaimerFooter", defaultValue: "This application uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(PolarL10n.string("apple_settings.aboutAndCreditsTitle", defaultValue: "About & Credits"))
        .onAppear { loadBundledLicenses() }
        .sheet(item: $selectedLicense) { doc in
            NavigationStack {
                ScrollView {
                    Text(doc.content)
                        .font(.system(.caption, design: .monospaced))
                        .foregroundStyle(PolarColors.ink)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding()
                }
                .background(PolarColors.canvas.ignoresSafeArea())
                .navigationTitle(displayTitle(for: doc))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button(L10n.Common.copy) {
                            UIPasteboard.general.string = doc.content
                        }
                        .foregroundStyle(PolarColors.ink)
                    }
                    ToolbarItem(placement: .topBarTrailing) {
                        Button(L10n.Common.done) { selectedLicense = nil }
                            .foregroundStyle(PolarColors.ink)
                    }
                }
            }
            .polarPreferences(appearancePreferences)
            .preferredColorScheme(appearancePreferences.resolvedColorScheme)
            .tint(PolarColors.ink)
        }
    }

    /// Signature Brand Horizon hero card (`PolarHorizonGlow` + `PolarBrandMark(56)` + `PolarWordmark(28)`).
    private var aboutBrandHero: some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.sheet, style: .continuous)
        let isDark = activeColorScheme == .dark
        return ZStack {
            PolarHorizonGlow(animated: false)

            VStack(spacing: 12) {
                PolarBrandMark(size: 56, color: PolarColors.ink)
                    .environment(\.layoutDirection, .leftToRight)
                    .shadow(color: isDark ? Color.black.opacity(0.28) : .clear, radius: 10, y: 4)

                PolarKit.PolarWordmark(height: 28)
                    .environment(\.layoutDirection, .leftToRight)
                    .shadow(color: isDark ? Color.black.opacity(0.24) : .clear, radius: 8, y: 3)

                Text(PolarL10n.format("apple_settings.versionWithBuild", defaultValue: "Version %1$@ (%2$@)", version, build))
                    .font(.polar(13, weight: .semibold, relativeTo: .footnote).monospacedDigit())
                    .foregroundStyle(PolarColors.ink)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 5)
                    .background(isDark ? PolarHorizonGlow.controlScrim : PolarColors.fill2, in: Capsule())
                    .overlay(Capsule().strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.5))

                Text(PolarL10n.string("apple_settings.aboutTagline", defaultValue: "A media player and library for content you are entitled to watch. Ships no third-party stream add-ons and hosts no media."))
                    .font(.polar(14, weight: .regular, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .multilineTextAlignment(.center)
                    .lineSpacing(3)
                    .padding(.horizontal, 8)
                    .shadow(color: isDark ? Color.black.opacity(0.25) : .clear, radius: 6, y: 1)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 28)
            .frame(maxWidth: .infinity)
        }
        .clipShape(shape)
        .overlay(shape.strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.75))
    }

    private func loadBundledLicenses() {
        guard bundledLicenses.isEmpty else { return }
        var loaded: [BundledLicenseDocument] = []
        var seenIDs: Set<String> = []
        let fm = FileManager.default

        func appendIfPresent(id: String, title: String, url: URL?) {
            guard !seenIDs.contains(id),
                  let url,
                  let content = try? String(contentsOf: url, encoding: .utf8),
                  !content.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                return
            }
            seenIDs.insert(id)
            loaded.append(BundledLicenseDocument(id: id, title: title, content: content))
        }

        // 1. Polarity core LICENSE / NOTICE files if bundled
        let rootNotices: [(id: String, resource: String, ext: String?, title: String)] = [
            ("root-license", "LICENSE", nil, "Polarity License (MIT)"),
            ("root-license", "LICENSE", "txt", "Polarity License (MIT)"),
            ("root-notice", "NOTICE", nil, "Third-Party Notices"),
            ("root-notice", "NOTICE", "txt", "Third-Party Notices"),
        ]
        for item in rootNotices {
            let url = Bundle.main.url(forResource: item.resource, withExtension: item.ext)
                ?? Bundle.main.url(forResource: item.resource, withExtension: item.ext, subdirectory: "Resources")
                ?? Bundle.main.url(forResource: item.resource, withExtension: item.ext, subdirectory: "licenses")
            appendIfPresent(id: item.id, title: item.title, url: url)
        }

        // 2. Bundled font notices (Polarity Sans & OpenDyslexic — SIL OFL 1.1)
        let fontFiles: [(resource: String, ext: String, title: String)] = [
            ("PolaritySans-OFL", "txt", "Polarity Sans (SIL OFL 1.1)"),
            ("PolaritySans-FONTLOG", "txt", "Polarity Sans Font Log"),
            ("OpenDyslexic-OFL", "txt", "OpenDyslexic (SIL OFL 1.1)"),
        ]
        for item in fontFiles {
            let url = Bundle.main.url(forResource: item.resource, withExtension: item.ext)
                ?? Bundle.main.url(forResource: item.resource, withExtension: item.ext, subdirectory: "Fonts")
                ?? Bundle.main.url(forResource: item.resource, withExtension: item.ext, subdirectory: "Resources/Fonts")
            appendIfPresent(id: "font-\(item.resource)", title: item.title, url: url)
        }

        // 3. Bundled libmpv / FFmpeg / LGPL framework notices
        let mpvDirs = [
            Bundle.main.resourceURL?.appendingPathComponent("licenses/mpv", isDirectory: true),
            Bundle.main.resourceURL?.appendingPathComponent("Resources/licenses/mpv", isDirectory: true),
        ].compactMap { $0 }

        for dir in mpvDirs {
            guard let files = try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) else { continue }
            let mpvDocs = files
                .filter { !$0.hasDirectoryPath }
                .sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }
            for url in mpvDocs {
                appendIfPresent(id: "mpv-\(url.lastPathComponent)", title: url.lastPathComponent, url: url)
            }
        }

        bundledLicenses = loaded
    }
}
