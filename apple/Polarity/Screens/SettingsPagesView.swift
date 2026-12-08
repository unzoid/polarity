import GameController
import PolarKit
import SwiftUI
import UIKit

// MARK: - Languages

/// The languages the settings offer, as ISO 639-1 codes the other apps also save (`PREFERRED_LANGUAGES`).
enum SettingsLanguages {
    static let preferred = [
        "en", "es", "fr", "de", "it", "pt", "pt-BR", "nl", "sv", "da", "no", "fi", "pl", "cs", "sk", "hu", "ro", "bg",
        "hr", "sr", "sl", "el", "tr", "ru", "uk", "ar", "he", "fa", "hi", "th", "vi", "id", "ms", "ja", "ko", "zh",
    ]

    /// TMDB metadata locales (`METADATA_LANGUAGES` in `src/lib/settings/schema.ts`).
    static let metadataLocales = [
        "en-US", "en-GB", "es-ES", "es-MX", "fr-FR", "de-DE", "it-IT", "pt-PT", "pt-BR", "nl-NL", "sv-SE", "da-DK", "nb-NO",
        "fi-FI", "pl-PL", "cs-CZ", "hu-HU", "ro-RO", "el-GR", "tr-TR", "ru-RU", "uk-UA", "ar-SA", "he-IL", "hi-IN", "th-TH",
        "vi-VN", "id-ID", "ja-JP", "ko-KR", "zh-CN", "zh-TW",
    ]

    static func name(_ code: String) -> String {
        Locale.current.localizedString(forIdentifier: code)?.capitalized(with: .current) ?? code
    }

    /// "Default"/"Off" first, then the languages (and the saved one, if it isn't listed).
    static func choices(current: String, none: String) -> [(String, String)] {
        let own = current == "same" || current == "original" ? "" : current
        let codes = !own.isEmpty && !preferred.contains(own) ? [own] + preferred : preferred
        return [("", none)] + codes.map { ($0, name($0)) }
    }

    static func metadataChoices(current: String) -> [(String, String)] {
        let codes = !current.isEmpty && !metadataLocales.contains(current) ? [current] + metadataLocales : metadataLocales
        return codes.map { ($0, name($0)) }
    }
}

// MARK: - Raw Rust Settings Helpers

/// Safe reader/patcher for `tmdbModules` in Rust `crates/app/src/store.rs::Settings`.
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

    static func patch(model: AppModel, mutate: (inout [String: Any]) -> Void) {
        guard let client = model.client else { return }
        var raw = rawDictionary(from: model)
        mutate(&raw)
        guard let data = try? JSONSerialization.data(withJSONObject: raw, options: []) else { return }
        let json = String(decoding: data, as: UTF8.self)
        do {
            try client.updateSettingsJson(json: json)
            try? client.flush()
            model.reloadLocalState()
            model.scheduleBackgroundSync()
        } catch {
            model.lastError = error.localizedDescription
        }
    }
}

// MARK: - Playback Settings

struct PlaybackSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()

    private let seekSteps = [5, 10, 15, 30]
    private let speeds: [Double] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0]

    var body: some View {
        Form {
            Section("Up Next & Autoplay") {
                Toggle("Autoplay Next Episode", isOn: binding(\.autoplayNext))
                    .tint(model.settings.resolvedAccentColor)
                if draft.autoplayNext {
                    Stepper(value: binding(\.autoplayCountdown), in: 3...60) {
                        Text("Countdown: \(draft.autoplayCountdown)s").monospacedDigit()
                    }
                    Stepper(value: binding(\.stillWatchingAfter), in: 0...12) {
                        Text(
                            draft.stillWatchingAfter == 0
                                ? "Still Watching: Never"
                                : "Still Watching: After \(draft.stillWatchingAfter) ep."
                        )
                        .monospacedDigit()
                    }
                }
                Picker("Next Up Prompt", selection: binding(\.nextUpTiming)) {
                    Text("When Credits Start").tag("credits")
                    Text("At the End").tag("end")
                }
            }

            Section("Skip & Resume") {
                Toggle("Auto-Skip Intros", isOn: binding(\.autoSkip))
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Auto-Skip Recaps", isOn: binding(\.autoSkipRecaps))
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Resume Where I Left Off", isOn: binding(\.resumePlayback))
                    .tint(model.settings.resolvedAccentColor)
                if draft.resumePlayback {
                    Stepper(value: binding(\.resumeRewind), in: 0...60, step: 5) {
                        Text(draft.resumeRewind == 0 ? "Back Up When Resuming: Off" : "Back Up When Resuming: \(draft.resumeRewind)s")
                            .monospacedDigit()
                    }
                }
                Stepper(value: binding(\.watchedThreshold), in: 50...100, step: 2) {
                    Text("Mark Watched at \(draft.watchedThreshold)%").monospacedDigit()
                }
            }

            Section("Player Controls & Speed") {
                Picker("Double-Tap Seek", selection: binding(\.seekStep)) {
                    ForEach(seekSteps, id: \.self) { step in
                        Text("\(step) seconds").tag(step)
                    }
                }
                Stepper(value: binding(\.controlsHideSecs), in: 1...15) {
                    Text("Auto-Hide Controls: \(draft.controlsHideSecs)s").monospacedDigit()
                }
                Picker("Time Display", selection: binding(\.timeDisplay)) {
                    Text("Time Left").tag("remaining")
                    Text("Elapsed / Total").tag("elapsed")
                    Text("Ends At").tag("endsAt")
                }
                Toggle("Timeline Scrub Previews", isOn: binding(\.seekPreviews))
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Remember Playback Speed", isOn: Binding(
                    get: { draft.rememberSpeed },
                    set: { remember in
                        draft.rememberSpeed = remember
                        draft.playbackSpeed = 1.0
                        model.saveSettings(draft)
                    }
                ))
                .tint(model.settings.resolvedAccentColor)
                Picker("Default Speed", selection: binding(\.playbackSpeed)) {
                    ForEach(speeds, id: \.self) { sp in
                        Text(sp == 1.0 ? "1× (Normal)" : String(format: "%.2g×", sp)).tag(sp)
                    }
                }
            }
        }
        .polarGroupedList()
        .navigationTitle("Playback")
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
    @State private var draft = PolarSettingsDocument()

    // Device-local subtitle timing & libmpv sound preferences
    @AppStorage("polarity.prefs.subtitleDelay") private var defaultDelay: Double = 0.0
    @AppStorage("polarity.prefs.dialogueBoost") private var dialogueBoost: Bool = false
    @AppStorage("polarity.prefs.volumeLeveling") private var volumeLeveling: Bool = false
    @AppStorage("polarity.prefs.drcProfile") private var drcProfile: String = "livingRoom"

    private var fonts: [(String, String)] { SubtitleStyleOptions.fonts(current: draft.subtitleFont) }
    private let colors = SubtitleStyleOptions.colors
    private let outlineColors = SubtitleStyleOptions.outlineColors

    /// Audio's list: Default, Original language, then the languages.
    private var audioChoices: [(String, String)] {
        let all = SettingsLanguages.choices(current: draft.audioLanguage, none: "Default")
        return [all[0], ("original", "Original Language")] + all.dropFirst()
    }

    private var isDefaultStyle: Bool {
        let d = PolarSettingsDocument()
        return draft.subtitleSize == d.subtitleSize
            && draft.subtitleRaise == d.subtitleRaise
            && draft.subtitleColor.caseInsensitiveCompare(d.subtitleColor) == .orderedSame
            && draft.subtitleOpacity == d.subtitleOpacity
            && draft.subtitleOutline == d.subtitleOutline
            && draft.subtitleOutlineColor.caseInsensitiveCompare(d.subtitleOutlineColor) == .orderedSame
            && draft.subtitleBackground == d.subtitleBackground
            && draft.subtitleFont == d.subtitleFont
            && draft.subtitleFontFromSubtitles == d.subtitleFontFromSubtitles
            && abs(defaultDelay) < 0.01
    }

    var body: some View {
        Form {
            Section("Preferred Languages") {
                Picker("Default Audio", selection: binding(\.audioLanguage)) {
                    ForEach(audioChoices, id: \.0) { code, name in
                        Text(name).tag(code)
                    }
                }
                Picker("Default Subtitles", selection: binding(\.subtitleLanguage)) {
                    ForEach(SettingsLanguages.choices(current: draft.subtitleLanguage, none: "Off"), id: \.0) { code, name in
                        Text(name).tag(code)
                    }
                }
                if !draft.subtitleLanguage.isEmpty {
                    Picker("Show Subtitles", selection: binding(\.subtitleMode)) {
                        Text("Always").tag("always")
                        Text("Only for Foreign Audio").tag("foreign")
                    }
                }
            }

            Section {
                SettingsSubtitlePreview(style: draft)
                    .listRowInsets(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))

                Picker("Font", selection: binding(\.subtitleFont)) {
                    ForEach(fonts, id: \.0) { font, label in
                        Text(label).tag(font)
                    }
                }
                Toggle("Keep Styled Subtitles' Own Font", isOn: binding(\.subtitleFontFromSubtitles))
                    .tint(model.settings.resolvedAccentColor)
                Stepper(value: binding(\.subtitleSize), in: 50...200, step: 10) {
                    Text("Size: \(draft.subtitleSize)%").monospacedDigit()
                }
                Stepper(value: binding(\.subtitleRaise), in: 0...40, step: 5) {
                    Text(draft.subtitleRaise == 0 ? "Position: Bottom" : "Vertical Lift: +\(draft.subtitleRaise)%")
                        .monospacedDigit()
                }
                Stepper(value: binding(\.subtitleOpacity), in: 20...100, step: 10) {
                    Text("Text Opacity: \(draft.subtitleOpacity)%").monospacedDigit()
                }

                HStack {
                    Text("Color")
                    Spacer()
                    colorSwatches(colors, selected: draft.subtitleColor) { hex in
                        draft.subtitleColor = hex
                        model.saveSettings(draft)
                    }
                }

                Picker("Outline", selection: binding(\.subtitleOutline)) {
                    Text("None").tag("none")
                    Text("Thin").tag("thin")
                    Text("Medium").tag("medium")
                    Text("Thick").tag("thick")
                }

                if draft.subtitleOutline != "none" {
                    HStack {
                        Text("Outline Color")
                        Spacer()
                        colorSwatches(outlineColors, selected: draft.subtitleOutlineColor) { hex in
                            draft.subtitleOutlineColor = hex
                            model.saveSettings(draft)
                        }
                    }
                }

                Stepper(value: binding(\.subtitleBackground), in: 0...100, step: 10) {
                    Text(draft.subtitleBackground == 0 ? "Background Box: Off" : "Background Box: \(draft.subtitleBackground)%")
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
                        Text("Default Delay")
                        Spacer()
                        Text(abs(defaultDelay) < 0.05 ? "0.0s" : String(format: "%+.1fs", defaultDelay))
                            .foregroundStyle(.secondary)
                            .monospacedDigit()
                    }
                }

                Button("Reset Subtitle Style to Default", role: .destructive) {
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
                Text("Subtitle Style")
            } footer: {
                Text("The font applies to plain subtitles, and to styled (ASS/SSA) ones when they don't keep their own. OpenDyslexic is licensed under the SIL Open Font License 1.1 (see About & Licenses).")
            }

            Section {
                Toggle("Boost Dialogue", isOn: $dialogueBoost)
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Even Out Volume", isOn: $volumeLeveling)
                    .tint(model.settings.resolvedAccentColor)
                Picker("Dynamic Range", selection: $drcProfile) {
                    Text("Pure").tag("pure")
                    Text("Living Room").tag("livingRoom")
                    Text("Late Night").tag("lateNight")
                }
            } header: {
                Text("Sound Defaults (libmpv)")
            } footer: {
                Text("Applies to this device's speakers when playing with libmpv.")
            }
        }
        .polarGroupedList()
        .navigationTitle("Subtitles & Audio")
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
        let tune = PlayerTuneState.loadSaved()
        dialogueBoost = tune.dialogueBoost
        volumeLeveling = tune.volumeLeveling
        switch tune.drcProfile {
        case .pure: drcProfile = "pure"
        case .lateNight: drcProfile = "lateNight"
        case .livingRoom: drcProfile = "livingRoom"
        }
    }

    private func syncSoundToPlayerTune() {
        var tune = PlayerTuneState.loadSaved()
        tune.dialogueBoost = dialogueBoost
        tune.volumeLeveling = volumeLeveling
        tune.drcProfile = switch drcProfile {
        case "pure": .pure
        case "lateNight": .lateNight
        default: .livingRoom
        }
        tune.save()
    }

    private func colorSwatches(
        _ options: [(String, String)],
        selected: String,
        pick: @escaping (String) -> Void
    ) -> some View {
        HStack(spacing: 2) {
            ForEach(options, id: \.0) { hex, name in
                let isSelected = hex.caseInsensitiveCompare(selected) == .orderedSame
                Button {
                    pick(hex)
                } label: {
                    Circle()
                        .fill(Color(polarHex: hex))
                        .frame(width: 26, height: 26)
                        .overlay(
                            Circle()
                                .strokeBorder(Color.primary.opacity(0.25), lineWidth: 0.75)
                        )
                        .padding(2)
                        .overlay(
                            Circle()
                                .strokeBorder(PolarColors.ink, lineWidth: isSelected ? 2 : 0)
                        )
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(name)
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

            Text("This is how your subtitles will look.")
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
                .strokeBorder(Color.white.opacity(0.12), lineWidth: 0.75)
        )
        .animation(.spring(duration: 0.28, bounce: 0), value: style)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Subtitle preview")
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
        Form {
            Section("Selection & Ranking") {
                Toggle("Auto-Pick Best Match Source", isOn: binding(\.autoPickSource))
                    .tint(model.settings.resolvedAccentColor)
                Picker("Sort Sources By", selection: binding(\.sourceSort)) {
                    Text("Best Match").tag("best")
                    Text("Highest Quality").tag("quality")
                    Text("Largest File").tag("sizeDesc")
                    Text("Smallest File").tag("sizeAsc")
                }
                Toggle(isOn: binding(\.preferScreenResolution)) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Match My Screen Resolution")
                        Text("This screen is \(screenLabel)")
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                    }
                }
                .tint(model.settings.resolvedAccentColor)
            }

            Section("Quality & Size Guardrails") {
                Picker("Max Resolution", selection: binding(\.maxResolution)) {
                    Text("Any (No Limit)").tag(0)
                    Text("4K (2160p)").tag(2160)
                    Text("1440p").tag(1440)
                    Text("1080p (Full HD)").tag(1080)
                    Text("720p (HD)").tag(720)
                    Text("480p (SD)").tag(480)
                }
                Stepper(value: binding(\.maxMovieSizeGb), in: 0...100, step: 2) {
                    Text(draft.maxMovieSizeGb == 0 ? "Max Movie Size: Any" : String(format: "Max Movie Size: %.0f GB", draft.maxMovieSizeGb))
                        .monospacedDigit()
                }
                Stepper(value: binding(\.maxEpisodeSizeGb), in: 0...30, step: 1) {
                    Text(draft.maxEpisodeSizeGb == 0 ? "Max Episode Size: Any" : String(format: "Max Episode Size: %.0f GB", draft.maxEpisodeSizeGb))
                        .monospacedDigit()
                }
                Toggle("Hide CAM / Telesync Releases", isOn: binding(\.hideCam))
                    .tint(model.settings.resolvedAccentColor)
            }

            Section {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 105), spacing: 8)], spacing: 8) {
                    ForEach(autoTagChoices, id: \.key) { item in
                        let selected = draft.sourceAutoTags.contains(item.key)
                        Button {
                            toggleAutoTag(item.key)
                        } label: {
                            Text(item.label)
                                .font(.polar(.caption, weight: .semibold))
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 8)
                                .padding(.horizontal, 10)
                                .background(
                                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                                        .fill(selected ? PolarColors.pillLight : PolarColors.fill2)
                                )
                                .foregroundStyle(selected ? PolarColors.pillInk : PolarColors.ink)
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
                .padding(.vertical, 4)
            } header: {
                Text("Turn On When Available")
            } footer: {
                Text("Automatically enables matching feature filter chips in the source picker when a title has them.")
            }

            Section {
                Toggle("Filters Hide Other Sources", isOn: binding(\.sourceFiltersHide))
                    .tint(model.settings.resolvedAccentColor)
            } footer: {
                Text("When off, filters in the source list sort matching sources first instead of hiding the rest.")
            }

            Section {
                HStack {
                    TextField("e.g. HC, 3D, KORSUB", text: binding(\.excludeKeywords))
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    if !draft.excludeKeywords.isEmpty {
                        Button {
                            draft.excludeKeywords = ""
                            model.saveSettings(draft)
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .foregroundStyle(.secondary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Clear excluded keywords")
                    }
                }
            } header: {
                Text("Hide Sources Containing")
            } footer: {
                if parsedKeywords.isEmpty {
                    Text("Comma-separated whole words to hide when ranking stream results.")
                } else {
                    Text("Hiding \(parsedKeywords.count) keyword\(parsedKeywords.count == 1 ? "" : "s"): \(parsedKeywords.joined(separator: ", ")).")
                }
            }
        }
        .polarGroupedList()
        .navigationTitle("Sources")
        .scrollDismissesKeyboard(.interactively)
        .onAppear { draft = model.settings }
        .onChange(of: model.settings) { _, updated in draft = updated }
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
    @State private var draft = PolarSettingsDocument()

    @AppStorage("polarity.prefs.animeTitles") private var animeTitles = "english"
    @AppStorage("polarity.prefs.animeScoreFormat") private var animeScoreFormat = "ten"
    @AppStorage("polarity.prefs.animeCardCountdown") private var animeCardCountdown = true
    @AppStorage("polarity.prefs.animeSkipFiller") private var animeSkipFiller = false
    @AppStorage("polarity.prefs.animeHideRecaps") private var animeHideRecaps = false
    @AppStorage("polarity.prefs.animeNo4k") private var animeNo4k = false
    @AppStorage("polarity.prefs.animeSpoilerTags") private var animeSpoilerTags = false

    /// Audio: Same as other titles, Original language, the usual anime languages, Default, then the rest.
    private var audioChoices: [(String, String)] {
        let pinned = ["ja", "en", "zh", "ko"]
        let all = SettingsLanguages.choices(current: draft.animeAudioLanguage, none: "Default")
        return [("same", "Same as Other Titles"), ("original", "Original Language")]
            + pinned.map { ($0, SettingsLanguages.name($0)) }
            + [all[0]]
            + all.dropFirst().filter { !pinned.contains($0.0) }
    }

    private var subtitleChoices: [(String, String)] {
        [("same", "Same as Other Titles")] + SettingsLanguages.choices(current: draft.animeSubtitleLanguage, none: "Off")
    }

    var body: some View {
        Form {
            Section("Anime Audio & Subtitles") {
                Picker("Anime Audio", selection: binding(\.animeAudioLanguage)) {
                    ForEach(audioChoices, id: \.0) { code, label in
                        Text(label).tag(code)
                    }
                }
                Picker("Anime Subtitles", selection: binding(\.animeSubtitleLanguage)) {
                    ForEach(subtitleChoices, id: \.0) { code, label in
                        Text(label).tag(code)
                    }
                }
            }

            Section {
                Picker("Anime Titles", selection: $animeTitles) {
                    Text("English").tag("english")
                    Text("Romaji").tag("romaji")
                    Text("Japanese").tag("native")
                }
                Picker("Score Format", selection: $animeScoreFormat) {
                    Text("Out of 10 (8.6)").tag("ten")
                    Text("Percentage (86%)").tag("percent")
                }
                Toggle("Show Airing Countdowns", isOn: $animeCardCountdown)
                    .tint(model.settings.resolvedAccentColor)
                Toggle("TMDB Anime Catalogs", isOn: binding(\.tmdbAnimeCatalogs))
                    .tint(model.settings.resolvedAccentColor)
            } header: {
                Text("Discovery & Display")
            } footer: {
                Text("When TMDB Anime Catalogs is enabled (with a TMDB key), evergreen anime shelves use TMDB Discover; otherwise they use AniList. Anime Hub also uses Fribb/anime-lists, Jikan, and AniSkip for franchise grouping, filler/recap badges, and OP/ED skip markers.")
            }

            Section("Episodes & Sources") {
                Toggle("Skip Filler Episodes", isOn: $animeSkipFiller)
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Hide Recap Episodes", isOn: $animeHideRecaps)
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Hide 4K Upscale Sources", isOn: $animeNo4k)
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Show Spoiler Tags", isOn: $animeSpoilerTags)
                    .tint(model.settings.resolvedAccentColor)
            }
        }
        .polarGroupedList()
        .navigationTitle("Anime")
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

struct ServicesSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()
    @State private var tmdbModules: [String: Bool] = [:]

    @State private var tmdbKey = ""
    @State private var mdblistKey = ""
    @State private var omdbKey = ""
    @State private var seekrKey = ""
    @State private var savedNotice: String?
    @State private var saveFeedbackNonce = 0
    @State private var modulesExpanded = false

    private var secrets: ConfiguredSecretsInfo { model.secretsStatus }

    private let tmdbModuleDefs: [(key: String, label: String, caption: String)] = [
        ("trailers", "Trailers", "Trailer candidates and extras from TMDB"),
        ("artwork", "Artwork", "Logos, backdrops, and posters from TMDB"),
        ("basicInfo", "Basic Info", "Descriptions, genres, and ratings"),
        ("details", "Details", "Runtime, status, country, and certification"),
        ("credits", "Credits", "Cast with photos, director, and writers"),
        ("productions", "Productions", "Production companies for movies"),
        ("networks", "Networks", "Networks for series"),
        ("episodes", "Episodes", "Episode titles, overviews, stills, and ratings"),
        ("moreLikeThis", "More Like This", "TMDB recommendations on title pages"),
        ("collections", "Collections", "Movie collections in release order"),
    ]

    private var hasPendingKeyInput: Bool {
        ![tmdbKey, mdblistKey, omdbKey, seekrKey]
            .allSatisfy { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }

    var body: some View {
        Form {
            if let savedNotice {
                Section {
                    Label(savedNotice, systemImage: "checkmark.circle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(.green)
                }
            }

            Section {
                Toggle("Enable TMDB Index", isOn: binding(\.tmdbEnabled))
                    .tint(model.settings.resolvedAccentColor)
                    .disabled(!secrets.hasTmdbKey && tmdbKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                keyEntryRow(
                    title: "TMDB API Key",
                    placeholder: secrets.hasTmdbKey ? "Enter new key to replace" : "Paste TMDB API key",
                    text: $tmdbKey,
                    isSaved: secrets.hasTmdbKey,
                    secretKeyName: "tmdbKey",
                    serviceName: "TMDB"
                )

                Picker("Metadata Language", selection: binding(\.language)) {
                    ForEach(SettingsLanguages.metadataChoices(current: draft.language), id: \.0) { code, label in
                        Text(label).tag(code)
                    }
                }

                DisclosureGroup("TMDB Metadata Modules", isExpanded: $modulesExpanded) {
                    Toggle("Anime Catalogs", isOn: binding(\.tmdbAnimeCatalogs))
                        .tint(model.settings.resolvedAccentColor)
                        .disabled(!secrets.hasTmdbKey || !draft.tmdbEnabled)
                    ForEach(tmdbModuleDefs, id: \.key) { mod in
                        Toggle(isOn: Binding(
                            get: { tmdbModules[mod.key] ?? true },
                            set: { enabled in
                                tmdbModules[mod.key] = enabled
                                let snapshot = tmdbModules
                                SettingsRawStore.patch(model: model) { raw in
                                    var mods = raw["tmdbModules"] as? [String: Any] ?? [:]
                                    mods[mod.key] = enabled
                                    for (k, v) in snapshot { mods[k] = v }
                                    raw["tmdbModules"] = mods
                                }
                            }
                        )) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(mod.label)
                                Text(mod.caption)
                                    .font(.polar(.caption2))
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .tint(model.settings.resolvedAccentColor)
                        .disabled(!secrets.hasTmdbKey || !draft.tmdbEnabled)
                    }
                }
            } header: {
                Text("TMDB (Active Index: \(model.indexSource))")
            } footer: {
                Text("API keys are stored securely in the iOS Keychain vault and never written in plaintext.")
            }

            Section {
                keyEntryRow(
                    title: "MDBList API Key",
                    placeholder: secrets.hasMdblistKey ? "Enter new key to replace" : "Paste MDBList key (optional)",
                    text: $mdblistKey,
                    isSaved: secrets.hasMdblistKey,
                    secretKeyName: "mdblistKey",
                    serviceName: "MDBList"
                )
                keyEntryRow(
                    title: "OMDb API Key",
                    placeholder: secrets.hasOmdbKey ? "Enter new key to replace" : "Paste OMDb key (optional)",
                    text: $omdbKey,
                    isSaved: secrets.hasOmdbKey,
                    secretKeyName: "omdbKey",
                    serviceName: "OMDb"
                )
            } header: {
                Text("Critic & Audience Scores Keys")
            } footer: {
                Text("Free keys from mdblist.com and omdbapi.com add IMDb, Rotten Tomatoes, Metacritic, Letterboxd, Trakt, and MAL scores.")
            }

            Section {
                Toggle("Show Timeline Previews", isOn: binding(\.seekPreviews))
                    .tint(model.settings.resolvedAccentColor)
                keyEntryRow(
                    title: "Seekr API Key",
                    placeholder: secrets.hasSeekrKey ? "Enter new key to replace" : "Paste Seekr key (optional)",
                    text: $seekrKey,
                    isSaved: secrets.hasSeekrKey,
                    secretKeyName: "seekrKey",
                    serviceName: "Seekr"
                )
            } header: {
                Text("Timeline Previews (Seekr)")
            } footer: {
                Text("Adds instant seek-bar sprite previews when supported for a title.")
            }

            Section {
                Button {
                    savePendingKeys()
                } label: {
                    HStack {
                        Spacer()
                        Label("Save API Keys to Keychain", systemImage: "key.fill")
                            .fontWeight(.semibold)
                        Spacer()
                    }
                }
                .disabled(!hasPendingKeyInput)
            }

            Section("Ratings Display") {
                Toggle("Show Title Ratings", isOn: binding(\.ratingsEnabled))
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Show Ratings on Hero Banners", isOn: binding(\.ratingsOnHero))
                    .tint(model.settings.resolvedAccentColor)
                    .disabled(!draft.ratingsEnabled)
                if draft.ratingsEnabled {
                    Toggle("IMDb", isOn: binding(\.ratingsImdb))
                        .tint(model.settings.resolvedAccentColor)
                    Toggle("TMDB", isOn: binding(\.ratingsTmdb))
                        .tint(model.settings.resolvedAccentColor)
                    Toggle("Rotten Tomatoes", isOn: binding(\.ratingsRottenTomatoes))
                        .tint(model.settings.resolvedAccentColor)
                    Toggle("Metacritic", isOn: binding(\.ratingsMetacritic))
                        .tint(model.settings.resolvedAccentColor)
                    Toggle("Trakt", isOn: binding(\.ratingsTrakt))
                        .tint(model.settings.resolvedAccentColor)
                    Toggle("Letterboxd", isOn: binding(\.ratingsLetterboxd))
                        .tint(model.settings.resolvedAccentColor)
                    Toggle("Audience Score", isOn: binding(\.ratingsAudience))
                        .tint(model.settings.resolvedAccentColor)
                    Toggle("MyAnimeList", isOn: binding(\.ratingsMal))
                        .tint(model.settings.resolvedAccentColor)
                }
            }
        }
        .polarGroupedList()
        .navigationTitle("Services & Keys")
        .scrollDismissesKeyboard(.interactively)
        .sensoryFeedback(.success, trigger: saveFeedbackNonce)
        .onAppear { reloadState() }
        .onChange(of: model.settings) { _, _ in reloadState() }
    }

    @ViewBuilder
    private func keyEntryRow(
        title: String,
        placeholder: String,
        text: Binding<String>,
        isSaved: Bool,
        secretKeyName: String,
        serviceName: String
    ) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(title)
                    .font(.polar(.subheadline, weight: .medium))
                Spacer()
                if isSaved {
                    Label("Saved", systemImage: "checkmark.seal.fill")
                        .font(.polar(.caption2, weight: .semibold))
                        .foregroundStyle(.green)
                    Button("Remove", role: .destructive) {
                        removeKey(secretKeyName: secretKeyName, serviceName: serviceName)
                    }
                    .font(.polar(.caption, weight: .semibold))
                    .buttonStyle(.borderless)
                } else {
                    Text("Not Set")
                        .font(.polar(.caption2))
                        .foregroundStyle(.secondary)
                }
            }

            SecureField(placeholder, text: text)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .onChange(of: text.wrappedValue) { _, _ in
                    savedNotice = nil
                }
        }
        .padding(.vertical, 2)
    }

    private func reloadState() {
        draft = model.settings
        tmdbModules = SettingsRawStore.tmdbModules(from: model)
    }

    private func savePendingKeys() {
        var overrides: [String: String?] = [:]
        var names: [String] = []
        let t = tmdbKey.trimmingCharacters(in: .whitespacesAndNewlines)
        let m = mdblistKey.trimmingCharacters(in: .whitespacesAndNewlines)
        let o = omdbKey.trimmingCharacters(in: .whitespacesAndNewlines)
        let s = seekrKey.trimmingCharacters(in: .whitespacesAndNewlines)
        if !t.isEmpty { overrides["tmdbKey"] = t; names.append("TMDB") }
        if !m.isEmpty { overrides["mdblistKey"] = m; names.append("MDBList") }
        if !o.isEmpty { overrides["omdbKey"] = o; names.append("OMDb") }
        if !s.isEmpty { overrides["seekrKey"] = s; names.append("Seekr") }
        guard !overrides.isEmpty else { return }

        model.saveSettings(draft, secretOverrides: overrides)
        tmdbKey = ""
        mdblistKey = ""
        omdbKey = ""
        seekrKey = ""
        reloadState()
        saveFeedbackNonce += 1
        savedNotice = "Saved \(names.joined(separator: ", ")) key\(names.count == 1 ? "" : "s") to Keychain — active index: \(model.indexSource)."
    }

    private func removeKey(secretKeyName: String, serviceName: String) {
        model.clearSecretKey(secretKeyName)
        reloadState()
        saveFeedbackNonce += 1
        savedNotice = "Removed \(serviceName) API key from Keychain — active index: \(model.indexSource)."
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

// MARK: - Appearance Settings

struct AppearanceSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()
    @State private var customColor: Color = Color(polarHex: "#5E5CE6")

    private var isCustomAccent: Bool {
        !PolarColors.accents.contains { $0.hex.caseInsensitiveCompare(draft.accentColor) == .orderedSame }
    }

    var body: some View {
        Form {
            Section("Theme & Accent") {
                Picker("Appearance", selection: binding(\.colorScheme)) {
                    Text("Dark").tag("dark")
                    Text("Light").tag("light")
                    Text("System").tag("system")
                }
                .pickerStyle(.segmented)

                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 5), spacing: 10) {
                    ForEach(PolarColors.accents) { item in
                        let selected = draft.accentColor.caseInsensitiveCompare(item.hex) == .orderedSame
                        Button {
                            applyAccent(item.hex)
                        } label: {
                            VStack(spacing: 4) {
                                Circle()
                                    .fill(item.color)
                                    .frame(width: 30, height: 30)
                                    .overlay(
                                        Image(systemName: "checkmark")
                                            .font(.system(size: 12, weight: .bold))
                                            .foregroundStyle(item.foreground)
                                            .opacity(selected ? 1 : 0)
                                    )
                                    .padding(2)
                                    .overlay(
                                        Circle()
                                            .strokeBorder(PolarColors.ink, lineWidth: selected ? 2 : 0)
                                    )
                                Text(item.label)
                                    .font(.polar(.caption2))
                                    .foregroundStyle(selected ? .primary : .secondary)
                                    .lineLimit(1)
                            }
                            .frame(minWidth: 44, minHeight: 48)
                            .contentShape(Rectangle())
                            .accessibilityElement(children: .ignore)
                            .accessibilityLabel(item.label)
                            .accessibilityAddTraits(selected ? .isSelected : [])
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.vertical, 4)
                .sensoryFeedback(.selection, trigger: draft.accentColor)

                ColorPicker(selection: $customColor, supportsOpacity: false) {
                    HStack(spacing: 8) {
                        Text("Custom Accent")
                        if isCustomAccent {
                            Text(draft.accentColor.uppercased())
                                .font(.system(.caption, design: .monospaced))
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                .onChange(of: customColor) { _, picked in
                    if let hex = Self.hexString(from: picked),
                       hex.caseInsensitiveCompare(draft.accentColor) != .orderedSame {
                        applyAccent(hex)
                    }
                }
            }

            Section("Typography & Accessibility") {
                Picker("App Font", selection: binding(\.uiFont)) {
                    Text("Polarity Sans").tag("polarity")
                    Text("System").tag("system")
                }
                Picker("Reduce Motion", selection: binding(\.reduceMotion)) {
                    Text("Follow iOS Setting").tag("system")
                    Text("Always Reduce").tag("on")
                    Text("Full Motion").tag("off")
                }
            }

            Section("Cards & Layout") {
                Picker("Poster Card Size", selection: binding(\.cardSize)) {
                    Text("Compact").tag("small")
                    Text("Standard").tag("medium")
                    Text("Large").tag("large")
                }
                Picker("Episode Layout", selection: binding(\.episodeLayout)) {
                    Text("Row").tag("row")
                    Text("List").tag("list")
                    Text("Grid (Long Seasons)").tag("grid")
                }
                Toggle("Show Card Titles", isOn: Binding(
                    get: { draft.showCardTitles },
                    set: { value in
                        draft.showCardTitles = value
                        if !value {
                            draft.showCardDetails = false
                        }
                        model.saveSettings(draft)
                    }
                ))
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Show Card Years & Details", isOn: Binding(
                    get: { draft.showCardTitles && draft.showCardDetails },
                    set: { value in
                        draft.showCardDetails = value
                        model.saveSettings(draft)
                    }
                ))
                .tint(model.settings.resolvedAccentColor)
                .disabled(!draft.showCardTitles)
                Toggle("Show Card Ratings", isOn: binding(\.showCardRatings))
                    .tint(model.settings.resolvedAccentColor)
                if draft.showCardRatings {
                    Picker("Rating Position", selection: binding(\.cardRatingPosition)) {
                        Text("On Poster").tag("poster")
                        Text("Under Poster").tag("below")
                    }
                }
                Toggle("Color-Code Rating Badges", isOn: binding(\.ratingColors))
                    .tint(model.settings.resolvedAccentColor)
            }
        }
        .polarGroupedList()
        .navigationTitle("Appearance")
        .scrollDismissesKeyboard(.interactively)
        .onAppear { syncFromModel() }
        .onChange(of: model.settings) { _, _ in syncFromModel() }
    }

    private func syncFromModel() {
        draft = model.settings
        customColor = Color(polarHex: draft.accentColor)
    }

    private func applyAccent(_ hex: String) {
        let normalized = hex.uppercased()
        draft.theme = "accent"
        draft.accentColor = normalized
        customColor = Color(polarHex: normalized)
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

    private static func hexString(from color: Color) -> String? {
        let ui = UIColor(color)
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        guard ui.getRed(&r, green: &g, blue: &b, alpha: &a) else { return nil }
        let clamp: (CGFloat) -> Int = { Int(round(min(max($0, 0), 1) * 255)) }
        return String(format: "#%02X%02X%02X", clamp(r), clamp(g), clamp(b))
    }
}

// MARK: - Browsing Settings

struct BrowsingSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()
    @State private var clearedNotice = false

    var body: some View {
        Form {
            Section("Home & Navigation") {
                Picker("Start Page", selection: binding(\.startPage)) {
                    Text("Home").tag("home")
                    Text("Movies").tag("movies")
                    Text("Shows").tag("series")
                    Text("Anime").tag("anime")
                    Text("Library").tag("library")
                    Text("Discover").tag("discover")
                }
                Toggle("Show Continue Watching", isOn: binding(\.showContinueWatching))
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Hero Banner Autoplay", isOn: binding(\.heroAutoplay))
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Show Release Calendar", isOn: binding(\.showCalendar))
                    .tint(model.settings.resolvedAccentColor)
            }

            Section("Title Pages & Trailers") {
                Toggle("Play Trailers on Title Pages", isOn: binding(\.trailerAutoplay))
                    .tint(model.settings.resolvedAccentColor)
                if draft.trailerAutoplay {
                    Toggle("Automatic Trailer Sound", isOn: binding(\.trailerSound))
                        .tint(model.settings.resolvedAccentColor)
                }
            }

            Section {
                Toggle("Blur Unwatched Episode Thumbnails", isOn: binding(\.hideEpisodeThumbs))
                    .tint(model.settings.resolvedAccentColor)
                Toggle("Hide Unwatched Episode Descriptions", isOn: binding(\.hideEpisodeDescriptions))
                    .tint(model.settings.resolvedAccentColor)
            } header: {
                Text("Spoiler Protection")
            } footer: {
                Text("Applies to unwatched episodes so plot twists stay hidden until you watch them.")
            }

            Section("Search History") {
                LabeledContent("Recent Searches", value: "\(model.recentSearches.count)")
                Button("Clear Recent Searches", role: .destructive) {
                    model.clearRecentSearches()
                    clearedNotice = true
                }
                .disabled(model.recentSearches.isEmpty)
                if clearedNotice {
                    Label("Cleared recent searches.", systemImage: "checkmark.circle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(.green)
                }
            }
        }
        .polarGroupedList()
        .navigationTitle("Browsing")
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
    @State private var connectedControllers: [ControllerSnapshot] = []

    @AppStorage("polarity.prefs.controllerAlerts") private var controllerAlerts = true
    @AppStorage("polarity.prefs.padLabels") private var padLabels = "auto"
    @AppStorage("polarity.prefs.padHints") private var padHints = true
    @AppStorage("polarity.prefs.padStick") private var padStick = true
    @AppStorage("polarity.prefs.padStickSensitivity") private var padStickSensitivity = "normal"
    @AppStorage("polarity.prefs.padRepeat") private var padRepeat = "normal"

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
                    HStack(spacing: 12) {
                        Image(systemName: "gamecontroller")
                            .font(.title2)
                            .foregroundStyle(.secondary)
                        VStack(alignment: .leading, spacing: 3) {
                            Text("No Controller Connected")
                                .font(.polar(.subheadline, weight: .semibold))
                            Text("Pair an Xbox, PlayStation DualSense, Switch Pro, or MFi controller in iOS Bluetooth Settings.")
                                .font(.polar(.caption))
                                .foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 4)
                } else {
                    ForEach(connectedControllers) { pad in
                        HStack(spacing: 12) {
                            Image(systemName: "gamecontroller.fill")
                                .font(.title3)
                                .foregroundStyle(.green)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(pad.name)
                                    .font(.polar(.subheadline, weight: .semibold))
                                Text(pad.category)
                                    .font(.polar(.caption))
                                    .foregroundStyle(.secondary)
                            }
                            Spacer()
                            if let level = pad.batteryLevel, level >= 0 {
                                Label("\(Int(round(level * 100)))%", systemImage: "battery.75")
                                    .font(.polar(.caption).monospacedDigit())
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            } header: {
                Text("Connected Controllers")
            }

            Section("Preferences") {
                Toggle("Connection Notices", isOn: $controllerAlerts)
                    .tint(model.settings.resolvedAccentColor)
                Picker("Button Labels", selection: $padLabels) {
                    Text("Match Controller").tag("auto")
                    Text("Xbox").tag("xbox")
                    Text("PlayStation").tag("playstation")
                    Text("Nintendo").tag("nintendo")
                }
                Toggle("Show Button Hints", isOn: $padHints)
                    .tint(model.settings.resolvedAccentColor)
            }

            Section("D-Pad & Analog Stick") {
                Picker("Repeat Speed", selection: $padRepeat) {
                    Text("Slow").tag("slow")
                    Text("Normal").tag("normal")
                    Text("Fast").tag("fast")
                }
                Toggle("Move with Left Stick", isOn: $padStick)
                    .tint(model.settings.resolvedAccentColor)
                if padStick {
                    Picker("Stick Sensitivity", selection: $padStickSensitivity) {
                        Text("Low (Tilt Further)").tag("low")
                        Text("Normal").tag("normal")
                        Text("High (Light Touch)").tag("high")
                    }
                }
            }

            Section {
                bindingRow(action: "Play / Pause", button: primaryPlayButton)
                bindingRow(action: "Close Player", button: primaryBackButton)
                bindingRow(action: "Seek Backward (\(model.settings.seekStep)s)", button: seekBackButtons)
                bindingRow(action: "Seek Forward (\(model.settings.seekStep)s)", button: seekForwardButtons)
                bindingRow(action: "Volume Up / Down", button: "D-Pad Up / Down")
            } header: {
                Text("Player Controls")
            } footer: {
                Text("Seek step matches Settings → Playback → Double-Tap Seek.")
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .navigationTitle("Controller & Gamepad")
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
                .foregroundStyle(.secondary)
        }
    }

    private var primaryPlayButton: String {
        switch padLabels {
        case "playstation": "Cross (×) / Options"
        case "nintendo": "B / Plus (+)"
        default: "A / Menu"
        }
    }

    private var primaryBackButton: String {
        switch padLabels {
        case "playstation": "Circle (○)"
        case "nintendo": "A"
        default: "B"
        }
    }

    private var seekBackButtons: String {
        switch padLabels {
        case "playstation": "L1 / D-Pad Left"
        case "nintendo": "L / D-Pad Left"
        default: "LB / D-Pad Left"
        }
    }

    private var seekForwardButtons: String {
        switch padLabels {
        case "playstation": "R1 / D-Pad Right"
        case "nintendo": "R / D-Pad Right"
        default: "RB / D-Pad Right"
        }
    }

    private func refreshControllers() {
        connectedControllers = GCController.controllers().enumerated().map { idx, c in
            ControllerSnapshot(
                id: "\(idx)-\(c.vendorName ?? "pad")",
                name: c.vendorName ?? "Game Controller",
                category: c.productCategory,
                batteryLevel: c.battery?.batteryLevel
            )
        }
    }
}

// MARK: - Advanced Settings (Video Defaults, Cache Clearing, Redacted Log Export & Reset)

struct AdvancedSettingsView: View {
    @Bindable var model: AppModel
    @State private var diagnostics = SmokeDiagnostics()
    @State private var cacheBytes: UInt64 = 0
    @State private var clearing = false
    @State private var confirmingClearCache = false
    @State private var confirmingResetSettings = false
    @State private var showingRedactedReport = false
    @State private var redactedReportText = ""
    @State private var copyFeedbackNonce = 0
    @State private var notice: String?

    @AppStorage("polarity.prefs.hwdec") private var hwdec = true
    @AppStorage("polarity.prefs.deband") private var deband = "off"
    @AppStorage("polarity.prefs.buffer") private var bufferSize = "normal"
    @AppStorage("polarity.prefs.hdrOutput") private var hdrOutput = "auto"

    var body: some View {
        List {
            if let notice {
                Section {
                    Label(notice, systemImage: "checkmark.circle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(.green)
                }
            }

            Section {
                LabeledContent("Video Engine", value: LibmpvProbe.probe().summary)
                Toggle("Hardware Decoding", isOn: $hwdec)
                    .tint(model.settings.resolvedAccentColor)
                Picker("Smooth Color Banding", selection: $deband) {
                    Text("Off").tag("off")
                    Text("Auto").tag("auto")
                    Text("On").tag("on")
                }
                Picker("HDR Output", selection: $hdrOutput) {
                    Text("Automatic").tag("auto")
                    Text("HDR on Screen").tag("screen")
                    Text("Convert to SDR").tag("sdr")
                }
                Picker("Read-Ahead Buffer", selection: $bufferSize) {
                    Text("Small (30s)").tag("small")
                    Text("Normal (90s)").tag("normal")
                    Text("Large (5 min)").tag("large")
                }
            } header: {
                Text("Video Engine (libmpv)")
            } footer: {
                Text("Turn off Hardware Decoding only if a specific stream shows green or glitchy frames.")
            }

            Section {
                LabeledContent(
                    "Cached Metadata & Artwork",
                    value: ByteCountFormatter.string(fromByteCount: Int64(cacheBytes), countStyle: .file)
                )
                Button(role: .destructive) {
                    confirmingClearCache = true
                } label: {
                    HStack {
                        Label("Clear Cache", systemImage: "trash")
                        Spacer()
                        if clearing { ProgressView() }
                    }
                }
                .disabled(clearing)
            } header: {
                Text("Cache")
            } footer: {
                Text("Clears temporary artwork and catalog caches. Your library, watch progress, accounts, and offline downloads are never removed.")
            }

            Section {
                Button {
                    let report = model.redactedSupportDetails()
                    UIPasteboard.general.string = report
                    copyFeedbackNonce += 1
                    notice = "Redacted diagnostics copied to clipboard."
                } label: {
                    Label("Copy Redacted Support Details", systemImage: "doc.on.doc")
                }

                ShareLink(item: model.redactedSupportDetails()) {
                    Label("Export Redacted Diagnostics", systemImage: "square.and.arrow.up")
                }

                Button {
                    redactedReportText = model.redactedSupportDetails()
                    showingRedactedReport = true
                } label: {
                    Label("Preview Redacted Report", systemImage: "doc.text.magnifyingglass")
                }

                NavigationLink(destination: SmokeView(diagnostics: diagnostics)) {
                    Label("Core & Player Diagnostics", systemImage: "cpu")
                }
            } header: {
                Text("Diagnostics")
            } footer: {
                Text("Exported details are strictly redacted: API keys, tokens, add-on URLs, emails, and private paths are never included.")
            }

            Section {
                Button(role: .destructive) {
                    confirmingResetSettings = true
                } label: {
                    Label("Reset All Settings", systemImage: "arrow.counterclockwise")
                }
            } header: {
                Text("Reset")
            } footer: {
                Text("Restores playback, subtitles, sources, appearance, and browsing preferences to defaults. Your library, watch history, profiles, add-ons, downloads, and API keys stay intact.")
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle("Advanced")
        .sensoryFeedback(.success, trigger: copyFeedbackNonce)
        .onAppear {
            cacheBytes = model.cacheSizeBytes()
            syncVideoFromPlayerTune()
        }
        .onChange(of: hwdec) { _, _ in syncVideoToPlayerTune() }
        .onChange(of: deband) { _, _ in syncVideoToPlayerTune() }
        .onChange(of: hdrOutput) { _, _ in syncVideoToPlayerTune() }
        .confirmationDialog("Clear Cache?", isPresented: $confirmingClearCache, titleVisibility: .visible) {
            Button("Clear Cache", role: .destructive) {
                Task { await clearCache() }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Temporary artwork and catalog caches will be cleared and re-fetched as needed.")
        }
        .confirmationDialog("Reset All Settings?", isPresented: $confirmingResetSettings, titleVisibility: .visible) {
            Button("Reset Settings to Defaults", role: .destructive) {
                resetAllSettings()
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Your library, watch history, profiles, add-ons, downloads, and Keychain API keys stay as they are.")
        }
        .sheet(isPresented: $showingRedactedReport) {
            NavigationStack {
                ScrollView {
                    Text(redactedReportText)
                        .font(.system(.caption, design: .monospaced))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding()
                }
                .background(PolarColors.canvas.ignoresSafeArea())
                .navigationTitle("Redacted Diagnostics")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button("Copy") {
                            UIPasteboard.general.string = redactedReportText
                            notice = "Redacted diagnostics copied to clipboard."
                        }
                        .foregroundStyle(PolarColors.ink)
                    }
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("Done") { showingRedactedReport = false }
                            .foregroundStyle(PolarColors.ink)
                    }
                }
            }
            .preferredColorScheme(model.settings.resolvedColorScheme)
            .tint(PolarColors.ink)
        }
    }

    private func clearCache() async {
        clearing = true
        let freed = await model.clearAllCaches()
        cacheBytes = model.cacheSizeBytes()
        let formatted = ByteCountFormatter.string(fromByteCount: Int64(freed), countStyle: .file)
        notice = "Cleared cache (\(formatted) reclaimed)."
        clearing = false
    }

    private func syncVideoFromPlayerTune() {
        guard UserDefaults.standard.dictionary(forKey: "polarity.player.tune.v1") != nil else { return }
        let tune = PlayerTuneState.loadSaved()
        hwdec = tune.hwdec
        deband = switch tune.deband {
        case .auto: "auto"
        case .on: "on"
        case .off: "off"
        }
        hdrOutput = switch tune.hdrMode {
        case .hdr: "screen"
        case .sdr: "sdr"
        case .auto: "auto"
        }
    }

    private func syncVideoToPlayerTune() {
        var tune = PlayerTuneState.loadSaved()
        tune.hwdec = hwdec
        tune.deband = switch deband {
        case "auto": .auto
        case "on": .on
        default: .off
        }
        tune.hdrMode = switch hdrOutput {
        case "screen", "hdr": .hdr
        case "sdr": .sdr
        default: .auto
        }
        tune.save()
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
            "polar.animeHideRecaps",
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
        model.notifications.episodesEnabled = true
        model.notifications.downloadsEnabled = true
        hwdec = true
        deband = "off"
        bufferSize = "normal"
        hdrOutput = "auto"
        notice = "All settings restored to defaults."
    }
}

// MARK: - About & Credits (Licensing per docs/licensing.md)

struct BundledLicenseDocument: Identifiable, Hashable {
    let id: String
    let title: String
    let content: String
}

struct AboutCreditsView: View {
    var colorScheme: ColorScheme? = nil

    private let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.24.0"
    private let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
    @State private var bundledLicenses: [BundledLicenseDocument] = []
    @State private var selectedLicense: BundledLicenseDocument?

    private let privacyURL = URL(string: "https://github.com/unzoid/polarity/blob/master/PRIVACY.md")
    private let termsURL = URL(string: "https://github.com/unzoid/polarity/blob/master/TERMS.md")
    private let releasesURL = URL(string: "https://github.com/unzoid/polarity/releases")

    private let dataCredits: [(name: String, url: String?, use: String)] = [
        ("TMDB", "https://www.themoviedb.org", "Catalogs, search, details, episodes, images, and trailers with your TMDB key. This application uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB."),
        ("Cinemeta (Stremio)", "https://www.stremio.com", "Catalogs and details without a TMDB key, and artwork."),
        ("IMDb", "https://www.imdb.com", "Title IDs, trailers, and cast photos."),
        ("AniList", "https://anilist.co", "Anime catalogs, details, and seasons."),
        ("Fribb/anime-lists & ani.zip", "https://github.com/Fribb/anime-lists", "Cross-service anime ID mapping and episode metadata."),
        ("TheTVDB", "https://thetvdb.com", "Anime episode titles, stills, and artwork via ani.zip."),
        ("MyAnimeList & Jikan", "https://myanimelist.net", "Anime lists (when linked, uses the MyAnimeList API) and filler/recap metadata."),
        ("Trakt", "https://trakt.tv", "History, watchlist, scrobbling, and ratings when linked. Polarity is not endorsed or certified by Trakt."),
        ("Simkl", "https://simkl.com", "Lists, history, scrobbling, and ratings when linked. The Simkl mark is a trademark of Simkl, shown unchanged from the file its API rules provide (api.simkl.org/api-rules); Polarity is not endorsed by Simkl."),
        ("Anime Filler List", "https://www.animefillerlist.com", "Filler episodes when Jikan has none."),
        ("AniSkip & IntroDB", "https://introdb.app", "Opening, ending, intro, recap, and credits skip timestamps."),
        ("MDBList & OMDb", "https://mdblist.com", "Multi-source ratings and awards with your API keys."),
        ("Seekr", "https://seekr.tv", "Seek preview thumbnails with your Seekr key."),
        ("OpenSubtitles", "https://www.opensubtitles.com", "Public subtitle search."),
        ("Wikidata & static-retrieval-mrl-en-v1", "https://www.wikidata.org", "CC0 title metadata and Apache-2.0 embeddings powering local offline natural-language search."),
    ]

    var body: some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Polarity for iOS & iPadOS")
                        .font(.polar(.title3, weight: .bold))
                    Text("Version \(version) (\(build))")
                        .font(.polar(.subheadline))
                        .foregroundStyle(.secondary)
                    Text("Polarity is a media player and library for content you are entitled to watch. It ships no third-party stream add-ons and hosts no media.")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                        .padding(.top, 2)
                }
                .padding(.vertical, 4)
            }

            Section("Legal & Release Notes") {
                if let privacyURL {
                    Link(destination: privacyURL) {
                        Label("Privacy Policy", systemImage: "hand.raised")
                    }
                }
                if let termsURL {
                    Link(destination: termsURL) {
                        Label("Terms of Use", systemImage: "doc.plaintext")
                    }
                }
                if let releasesURL {
                    Link(destination: releasesURL) {
                        Label("Release Notes", systemImage: "sparkles.rectangle.stack")
                    }
                }
            }

            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Polarity — MIT License")
                        .font(.polar(.subheadline, weight: .semibold))
                    Text("UniFFI Rust/Swift Bindings — Mozilla Public License 2.0 (MPL-2.0)")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                    Text("Polarity Sans & OpenDyslexic Fonts — SIL Open Font License 1.1 (OFL-1.1)")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                    Text("libmpv, FFmpeg, libplacebo & FriBidi — GNU LGPLv2.1 or later (linked dynamically as separate frameworks so each may be relinked from the published source archive Sources-Polarity-\(version)-iOS-mpv.tar.xz). Static permissive components: dav1d (BSD-2-Clause), libass (ISC), FreeType (FTL), HarfBuzz (MIT).")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, 4)

                if bundledLicenses.isEmpty {
                    Text("No bundled license text files detected in this build.")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(bundledLicenses) { doc in
                        Button {
                            selectedLicense = doc
                        } label: {
                            HStack {
                                Label(doc.title, systemImage: "doc.text")
                                    .font(.polar(.subheadline))
                                Spacer()
                                Image(systemName: "chevron.right")
                                    .font(.polar(.caption))
                                    .foregroundStyle(.tertiary)
                            }
                        }
                        .foregroundStyle(.primary)
                    }
                }
            } header: {
                Text("Open-Source Licenses & LGPL Notice")
            }

            Section {
                ForEach(dataCredits, id: \.name) { credit in
                    VStack(alignment: .leading, spacing: 4) {
                        HStack {
                            Text(credit.name)
                                .font(.polar(.subheadline, weight: .semibold))
                            Spacer()
                            if let urlStr = credit.url, let url = URL(string: urlStr) {
                                Link("Site", destination: url)
                                    .font(.polar(.caption))
                            }
                        }
                        Text(credit.use)
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                    }
                    .padding(.vertical, 2)
                }
            } header: {
                Text("Data Sources & Third-Party Credits")
            } footer: {
                Text("This application uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.")
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .navigationTitle("About & Credits")
        .onAppear { loadBundledLicenses() }
        .sheet(item: $selectedLicense) { doc in
            NavigationStack {
                ScrollView {
                    Text(doc.content)
                        .font(.system(.caption, design: .monospaced))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding()
                }
                .background(PolarColors.canvas.ignoresSafeArea())
                .navigationTitle(doc.title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("Done") { selectedLicense = nil }
                            .foregroundStyle(PolarColors.ink)
                    }
                }
            }
            .preferredColorScheme(colorScheme)
            .tint(PolarColors.ink)
        }
    }

    private func loadBundledLicenses() {
        guard bundledLicenses.isEmpty else { return }
        var loaded: [BundledLicenseDocument] = []
        let fm = FileManager.default

        // 1. Bundled font notices (Polarity Sans & OpenDyslexic — SIL OFL 1.1)
        let fontFiles: [(resource: String, ext: String, title: String)] = [
            ("PolaritySans-OFL", "txt", "Polarity Sans (SIL OFL 1.1)"),
            ("PolaritySans-FONTLOG", "txt", "Polarity Sans Font Log"),
            ("OpenDyslexic-OFL", "txt", "OpenDyslexic (SIL OFL 1.1)"),
        ]
        for item in fontFiles {
            let url = Bundle.main.url(forResource: item.resource, withExtension: item.ext)
                ?? Bundle.main.url(forResource: item.resource, withExtension: item.ext, subdirectory: "Fonts")
            if let url, let content = try? String(contentsOf: url, encoding: .utf8) {
                loaded.append(BundledLicenseDocument(id: "font-\(item.resource)", title: item.title, content: content))
            }
        }

        // 2. Bundled libmpv / FFmpeg / LGPL framework notices
        if let dir = Bundle.main.resourceURL?.appendingPathComponent("licenses/mpv", isDirectory: true),
           let files = try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) {
            let mpvDocs = files
                .filter { !$0.hasDirectoryPath }
                .sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }
                .compactMap { url -> BundledLicenseDocument? in
                    guard let content = try? String(contentsOf: url, encoding: .utf8) else { return nil }
                    return BundledLicenseDocument(id: "mpv-\(url.lastPathComponent)", title: url.lastPathComponent, content: content)
                }
            loaded.append(contentsOf: mpvDocs)
        }

        bundledLicenses = loaded
    }
}
