import PolarKit
import SwiftUI

/// The player's "choose something" moments (`src/components/player/OptionsOverlay.tsx`): Speed, Audio &
/// Subtitles, Options and Episodes all open over the playing video the same way. The picture frosts and
/// darkens behind (it keeps playing), the panel's columns rise in, and a close sits at the top right.
struct PlayerPanelShell<Content: View>: View {
    let title: String?
    let onClose: () -> Void
    @ViewBuilder let content: () -> Content

    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @State private var shown = false

    var body: some View {
        ZStack(alignment: .topTrailing) {
            Group {
                if reduceTransparency {
                    Color.black.opacity(0.9)
                } else {
                    ZStack {
                        Rectangle().fill(.ultraThinMaterial)
                        Color.black.opacity(0.55)
                    }
                }
            }
            .ignoresSafeArea()
            .contentShape(Rectangle())
            .onTapGesture(perform: onClose)

            VStack(spacing: 0) {
                if let title {
                    Text(title)
                        .font(.polar(22, weight: .bold))
                        .tracking(-0.3)
                        .foregroundStyle(.white)
                        .padding(.top, 18)
                        .padding(.bottom, 6)
                }
                content()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .offset(y: shown || reduceMotion ? 0 : 10)
            .opacity(shown ? 1 : 0)

            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.polar(20, weight: .medium))
                    .foregroundStyle(.white)
                    .frame(width: 44, height: 44)
            }
            .buttonStyle(.plain)
            .padding(.top, 8)
            .padding(.trailing, 14)
            .accessibilityLabel("Close")
        }
        .onAppear {
            withAnimation(.spring(duration: 0.45, bounce: 0)) { shown = true }
        }
    }
}

// MARK: - Speed

/// Playback speed as Netflix's player has it: a sheet that rises over the foot of the picture (the video and the
/// top of the controls stay in view), a thin track filled white up to a white capsule knob, the speeds under it,
/// the chosen one bold with "Normal" beneath 1x, and a close beside the track. Tap or drag; it snaps to a speed.
struct PlayerSpeedSheet: View {
    @Bindable var controller: PolarPlayerController
    let onClose: () -> Void

    static let speeds: [Double] = [0.5, 0.75, 1, 1.25, 1.5, 2]

    var body: some View {
        GeometryReader { geo in
            let trackWidth = geo.size.width > 600 ? min(geo.size.width * 0.58, 620) : geo.size.width - 120
            VStack(spacing: 0) {
                Spacer(minLength: 0)
                ZStack(alignment: .top) {
                    LinearGradient(
                        colors: [Color(white: 0.2), Color(white: 0.13)],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                    .opacity(0.97)
                    .clipShape(UnevenRoundedRectangle(topLeadingRadius: 18, topTrailingRadius: 18, style: .continuous))
                    .ignoresSafeArea(edges: [.bottom, .horizontal])

                    HStack(alignment: .top, spacing: 0) {
                        Spacer(minLength: 0)
                        SpeedTrack(speeds: Self.speeds, value: controller.speed) { controller.setSpeed($0) }
                            .frame(width: trackWidth)
                        Spacer(minLength: 0)
                    }
                    .padding(.top, 28)
                    .overlay(alignment: .topTrailing) {
                        Button(action: onClose) {
                            Image(systemName: "xmark")
                                .font(.polar(20, weight: .regular))
                                .foregroundStyle(.white)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .padding(.top, 20)
                        .padding(.trailing, geo.size.width > 600 ? max(24, (geo.size.width - trackWidth) / 2 - 140) : 8)
                        .accessibilityLabel("Close playback speed")
                    }
                }
                .frame(height: min(150, geo.size.height * 0.4))
            }
        }
    }
}

/// The speed track itself (the knob rides the white fill's end; labels sit under each stop).
struct SpeedTrack: View {
    let speeds: [Double]
    let value: Double
    let onChange: (Double) -> Void

    @State private var dragging = false

    private var index: Int {
        speeds.firstIndex { abs($0 - value) < 0.01 } ?? speeds.firstIndex(of: 1) ?? 0
    }

    var body: some View {
        GeometryReader { geo in
            let inset: CGFloat = 20
            let run = geo.size.width - inset * 2
            let last = max(speeds.count - 1, 1)
            let x: (Int) -> CGFloat = { inset + run * CGFloat($0) / CGFloat(last) }
            ZStack(alignment: .topLeading) {
                // Track and fill.
                Capsule().fill(Color.white.opacity(0.28))
                    .frame(width: run, height: 4)
                    .position(x: inset + run / 2, y: 14)
                Capsule().fill(Color.white)
                    .frame(width: max(0, x(index) - inset), height: 4)
                    .position(x: inset + (x(index) - inset) / 2, y: 14)
                // Knob.
                Capsule().fill(Color.white)
                    .frame(width: dragging ? 42 : 38, height: dragging ? 30 : 27)
                    .shadow(color: .black.opacity(0.25), radius: 3, y: 1)
                    .position(x: x(index), y: 14)
                // Labels.
                ForEach(Array(speeds.enumerated()), id: \.offset) { i, s in
                    VStack(spacing: 6) {
                        Text(String(format: "%gx", s))
                            .font(.polar(17, weight: i == index ? .bold : .regular).monospacedDigit())
                            .foregroundStyle(i == index ? .white : .white.opacity(0.55))
                        if s == 1 {
                            Text("Normal")
                                .font(.polar(15, weight: .regular))
                                .foregroundStyle(.white.opacity(i == index ? 0.95 : 0.5))
                        }
                    }
                    .fixedSize()
                    .position(x: x(i), y: 54 + (s == 1 ? 11 : 0))
                }
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { g in
                        dragging = true
                        let p = min(1, max(0, (g.location.x - inset) / max(run, 1)))
                        let i = Int((p * CGFloat(last)).rounded())
                        if abs(speeds[i] - value) > 0.001 { onChange(speeds[i]) }
                    }
                    .onEnded { _ in dragging = false }
            )
            .animation(.spring(duration: 0.28, bounce: 0.05), value: index)
            .animation(.easeOut(duration: 0.15), value: dragging)
        }
        .frame(height: 96)
        .sensoryFeedback(.selection, trigger: index)
        .accessibilityElement()
        .accessibilityLabel("Playback speed")
        .accessibilityValue(value == 1 ? "Normal" : String(format: "%gx", value))
        .accessibilityAdjustableAction { dir in
            let i = dir == .increment ? min(speeds.count - 1, index + 1) : max(0, index - 1)
            onChange(speeds[i])
        }
    }
}

// MARK: - Audio & Subtitles

/// Audio and Subtitles as Netflix's player lays them out: the picture frosted dark behind, two columns under bold
/// headings, a check beside what's on, the languages you're most likely to want first, a rule, then the rest.
/// Narrow (portrait) the headings become tabs over one list. Subtitle style is a row at the foot of Subtitles.
struct PlayerTracksPanel: View {
    @Bindable var controller: PolarPlayerController
    @Bindable var model: AppModel
    let isAnime: Bool
    let onClose: () -> Void

    @Environment(\.motionReduced) private var reduceMotion
    @State private var tab = 0
    @State private var styling = false
    @State private var shown = false

    private var audioTracks: [PlaybackTrack] { controller.tracks.filter { $0.kind == "audio" } }
    private var subtitleTracks: [PlaybackTrack] { controller.tracks.filter { $0.kind == "sub" } }

    /// The device's language and English: what goes above the rule.
    private var preferred: Set<String> {
        var out: Set<String> = ["en"]
        if let lang = Locale.current.language.languageCode?.identifier { out.insert(lang) }
        return out
    }

    private func isPreferred(_ code: String?) -> Bool {
        guard let code = code?.lowercased(), !code.isEmpty else { return true }
        let short = String(code.prefix(2))
        let iso3: [String: String] = ["eng": "en", "fre": "fr", "fra": "fr", "ger": "de", "deu": "de", "spa": "es", "ita": "it", "jpn": "ja", "dut": "nl", "nld": "nl", "por": "pt", "rus": "ru", "kor": "ko", "chi": "zh", "zho": "zh"]
        return preferred.contains(iso3[code] ?? short)
    }

    var body: some View {
        GeometryReader { geo in
            let wide = geo.size.width > 600
            ZStack(alignment: .topTrailing) {
                ZStack {
                    Rectangle().fill(.ultraThinMaterial)
                    Color.black.opacity(0.62)
                }
                .ignoresSafeArea()
                .contentShape(Rectangle())
                .onTapGesture(perform: onClose)

                Group {
                    if wide {
                        HStack(alignment: .top, spacing: geo.size.width * 0.04) {
                            column(heading: "Audio", active: true) { audioRows }
                            column(heading: styling ? "Subtitle Style" : "Subtitles", active: true) { subtitleRows }
                        }
                        .padding(.leading, geo.size.width * 0.1)
                        .padding(.trailing, 90)
                    } else {
                        VStack(alignment: .leading, spacing: 18) {
                            HStack(spacing: 26) {
                                tabHeading("Audio", index: 0)
                                tabHeading("Subtitles", index: 1)
                            }
                            .padding(.top, 6)
                            list { if tab == 0 { audioRows } else { subtitleRows } }
                        }
                        .padding(.leading, 28)
                        .padding(.trailing, 20)
                    }
                }
                .padding(.top, 34)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .opacity(shown ? 1 : 0)
                .offset(y: shown || reduceMotion ? 0 : 10)

                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.polar(22, weight: .light))
                        .foregroundStyle(.white)
                        .frame(width: 48, height: 48)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.top, 18)
                .padding(.trailing, 18)
                .accessibilityLabel("Close")
            }
        }
        .onAppear { withAnimation(.spring(duration: 0.4, bounce: 0)) { shown = true } }
    }

    private func tabHeading(_ title: String, index: Int) -> some View {
        Button {
            withAnimation(.easeOut(duration: 0.18)) { tab = index }
        } label: {
            Text(title)
                .font(.polar(26, weight: .bold))
                .foregroundStyle(tab == index ? .white : .white.opacity(0.4))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(tab == index ? .isSelected : [])
    }

    private func column<Rows: View>(heading: String, active: Bool, @ViewBuilder rows: () -> Rows) -> some View {
        VStack(alignment: .leading, spacing: 18) {
            Text(heading)
                .font(.polar(26, weight: .bold))
                .foregroundStyle(.white)
                .padding(.leading, 2)
            list(rows)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func list<Rows: View>(@ViewBuilder _ rows: () -> Rows) -> some View {
        ScrollView(showsIndicators: false) {
            VStack(alignment: .leading, spacing: 0) { rows() }
                .padding(.bottom, 40)
        }
        .mask(LinearGradient(stops: [.init(color: .black, location: 0), .init(color: .black, location: 0.86), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
    }

    @ViewBuilder
    private var audioRows: some View {
        if audioTracks.isEmpty {
            TrackRow(label: "Default", selected: true) {}
        } else {
            let first = audioTracks.filter { $0.selected || isPreferred($0.lang) }
            let rest = audioTracks.filter { !($0.selected || isPreferred($0.lang)) }
            ForEach(first) { t in
                TrackRow(label: t.label, selected: t.selected) { controller.selectAudioTrack(t) }
            }
            if !rest.isEmpty {
                TrackDivider()
                ForEach(rest) { t in
                    TrackRow(label: t.label, selected: t.selected) { controller.selectAudioTrack(t) }
                }
            }
        }
    }

    @ViewBuilder
    private var subtitleRows: some View {
        if styling {
            TrackRow(label: "Subtitles", icon: "chevron.left", selected: false) {
                withAnimation(.easeOut(duration: 0.2)) { styling = false }
            }
            TrackDivider()
            SubtitleStyleControls(controller: controller, model: model, isAnime: isAnime)
            TrackDivider()
            TrackRow(label: "Reset to Default", icon: "arrow.counterclockwise", selected: false) {
                resetSubtitleStyle()
            }
        } else {
            let first = subtitleTracks.filter { $0.selected || isPreferred($0.lang) }
            let rest = subtitleTracks.filter { !($0.selected || isPreferred($0.lang)) }
            TrackRow(label: "Off", selected: subtitleTracks.allSatisfy { !$0.selected }) {
                controller.selectSubtitleTrack(nil)
            }
            ForEach(first) { t in
                TrackRow(label: t.label, selected: t.selected) { controller.selectSubtitleTrack(t) }
            }
            if !rest.isEmpty {
                TrackDivider()
                ForEach(rest) { t in
                    TrackRow(label: t.label, selected: t.selected) { controller.selectSubtitleTrack(t) }
                }
            }
            if !controller.externalSubtitles.isEmpty {
                TrackDivider()
                ForEach(controller.externalSubtitles, id: \.url) { sub in
                    TrackRow(label: languageName(sub.lang), detail: sub.addon, selected: false) {
                        controller.selectExternalSubtitle(sub)
                    }
                }
            }
            if controller.engineKind == .libmpv {
                TrackDivider()
                TrackRow(label: "Subtitle Style", icon: "textformat.size", selected: false) {
                    withAnimation(.easeOut(duration: 0.2)) { styling = true }
                }
            }
        }
    }

    private func languageName(_ code: String) -> String {
        Locale.current.localizedString(forLanguageCode: code) ?? code.uppercased()
    }

    /// Subtitle Style's defaults (`DEFAULT_SUBTITLE_STYLE`), and no delay.
    private func resetSubtitleStyle() {
        let d = SubtitleStyleOptions.defaults
        var next = model.settings
        next.subtitleSize = d.subtitleSize
        next.subtitleRaise = d.subtitleRaise
        next.subtitleColor = d.subtitleColor
        next.subtitleOpacity = d.subtitleOpacity
        next.subtitleOutline = d.subtitleOutline
        next.subtitleOutlineColor = d.subtitleOutlineColor
        next.subtitleBackground = d.subtitleBackground
        next.subtitleFont = d.subtitleFont
        next.subtitleFontFromSubtitles = d.subtitleFontFromSubtitles
        model.saveSettings(next)
        var appearance = controller.subtitleAppearance
        appearance.delaySeconds = 0
        controller.applySubtitleAppearance(appearance)
        controller.applySubtitleStyle(from: next.playerPreferences(isAnime: isAnime))
    }
}

/// A row in Netflix's track lists: a check beside the one that's on (bold, white), the rest quieter.
private struct TrackRow: View {
    let label: String
    var detail: String? = nil
    var icon: String? = nil
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Group {
                    if let icon {
                        Image(systemName: icon).font(.polar(17, weight: .regular))
                    } else {
                        Image(systemName: "checkmark").font(.polar(20, weight: .semibold)).opacity(selected ? 1 : 0)
                    }
                }
                .frame(width: 26)
                HStack(spacing: 8) {
                    Text(label)
                        .font(.polar(18, weight: selected ? .bold : .regular))
                        .lineLimit(1)
                    if let detail {
                        Text(detail)
                            .font(.polar(13))
                            .foregroundStyle(.white.opacity(0.4))
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: 0)
            }
            .foregroundStyle(selected ? .white : .white.opacity(0.72))
            .frame(minHeight: 46)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct TrackDivider: View {
    var body: some View {
        Rectangle()
            .fill(Color.white.opacity(0.2))
            .frame(height: 1)
            .padding(.vertical, 12)
            .padding(.trailing, 20)
    }
}

/// The subtitle looks the apps share (`SubtitleSettings.tsx`), for the player's Subtitle Style and Settings.
enum SubtitleStyleOptions {
    /// Family names as the other apps save them: the device's default first (a default saved on Windows stays
    /// the default here), the iOS faces libass finds, and the bundled OpenDyslexic.
    static func fonts(current: String) -> [(String, String)] {
        let platformDefault = PlayerPreferences.platformDefaultFonts.contains(current) ? current : "Helvetica Neue"
        let list = [(platformDefault, "Default")]
            + ["OpenDyslexic", "Polarity Sans", "Avenir Next", "Futura", "Georgia", "Times New Roman", "Menlo"].map { ($0, $0) }
        return list.contains { $0.0 == current } ? list : list + [(current, current)]
    }

    static let colors: [(String, String)] = [
        ("#FFFFFF", "White"), ("#FFE45C", "Yellow"), ("#6BE3FF", "Cyan"), ("#7CF29A", "Green"), ("#FF8AD8", "Pink"),
    ]
    static let outlineColors: [(String, String)] = [("#000000", "Black"), ("#4A4A4A", "Grey"), ("#FFFFFF", "White")]
    static let outlines: [(String, String)] = [("none", "None"), ("thin", "Thin"), ("medium", "Medium"), ("thick", "Thick")]
    static let backgrounds: [(Int, String)] = [(0, "None"), (40, "Light"), (75, "Dark")]
    static let defaults = PolarSettingsDocument()
}

/// Subtitle Style (`PhoneSubtitleStyle.tsx`): a line drawn the way subtitles will be, then the font, size,
/// position, colour, opacity, outline and background, each applied at once and kept for every title; the
/// delay is for this video only.
private struct SubtitleStyleControls: View {
    @Bindable var controller: PolarPlayerController
    @Bindable var model: AppModel
    let isAnime: Bool

    private var style: PolarSettingsDocument { model.settings }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SubtitlePreview(style: style)
                .padding(.bottom, 14)

            row("Font") {
                Menu {
                    Button {
                        change { $0.subtitleFontFromSubtitles = true }
                    } label: {
                        if style.subtitleFontFromSubtitles { Label("From the Subtitles", systemImage: "checkmark") } else { Text("From the Subtitles") }
                    }
                    Divider()
                    ForEach(SubtitleStyleOptions.fonts(current: style.subtitleFont), id: \.0) { font, label in
                        Button {
                            change { $0.subtitleFont = font; $0.subtitleFontFromSubtitles = false }
                        } label: {
                            if !style.subtitleFontFromSubtitles && style.subtitleFont == font {
                                Label(label, systemImage: "checkmark")
                            } else {
                                Text(label)
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Text(fontLabel).lineLimit(1)
                        Image(systemName: "chevron.up.chevron.down").font(.polar(12, weight: .semibold))
                    }
                    .font(.polar(16, weight: .semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 14)
                    .frame(height: 36)
                    .background(Color.white.opacity(0.12), in: Capsule())
                }
            }
            stepper("Size", value: "\(style.subtitleSize)%",
                    minus: style.subtitleSize > 60 ? { change { $0.subtitleSize = max(60, $0.subtitleSize - 10) } } : nil,
                    plus: style.subtitleSize < 180 ? { change { $0.subtitleSize = min(180, $0.subtitleSize + 10) } } : nil)
            stepper("Position", value: style.subtitleRaise == 0 ? "Bottom" : "+\(style.subtitleRaise)%",
                    minus: style.subtitleRaise > 0 ? { change { $0.subtitleRaise = max(0, $0.subtitleRaise - 5) } } : nil,
                    plus: style.subtitleRaise < 40 ? { change { $0.subtitleRaise = min(40, $0.subtitleRaise + 5) } } : nil)
            row("Color") {
                swatches(SubtitleStyleOptions.colors, selected: style.subtitleColor) { hex in change { $0.subtitleColor = hex } }
            }
            stepper("Opacity", value: "\(style.subtitleOpacity)%",
                    minus: style.subtitleOpacity > 30 ? { change { $0.subtitleOpacity = max(30, $0.subtitleOpacity - 10) } } : nil,
                    plus: style.subtitleOpacity < 100 ? { change { $0.subtitleOpacity = min(100, $0.subtitleOpacity + 10) } } : nil)
            row("Outline") {
                chips(SubtitleStyleOptions.outlines, selected: style.subtitleOutline) { v in change { $0.subtitleOutline = v } }
            }
            if style.subtitleOutline != "none" {
                row("Outline Color") {
                    swatches(SubtitleStyleOptions.outlineColors, selected: style.subtitleOutlineColor) { hex in change { $0.subtitleOutlineColor = hex } }
                }
                .transition(.opacity)
            }
            row("Background") {
                chips(SubtitleStyleOptions.backgrounds, selected: style.subtitleBackground) { v in change { $0.subtitleBackground = v } }
            }
            stepper("Delay", value: String(format: "%+.1fs", controller.subtitleAppearance.delaySeconds),
                    minus: { delay(-0.1) }, plus: { delay(0.1) })
        }
        .animation(.spring(duration: 0.3, bounce: 0), value: style.subtitleOutline)
    }

    private var fontLabel: String {
        if style.subtitleFontFromSubtitles { return "From the Subtitles" }
        return SubtitleStyleOptions.fonts(current: style.subtitleFont).first { $0.0 == style.subtitleFont }?.1 ?? style.subtitleFont
    }

    /// Saves a change for every title and restyles what's showing now.
    private func change(_ edit: (inout PolarSettingsDocument) -> Void) {
        var next = model.settings
        edit(&next)
        guard next != model.settings else { return }
        model.saveSettings(next)
        controller.applySubtitleStyle(from: next.playerPreferences(isAnime: isAnime))
    }

    private func delay(_ by: Double) {
        var next = controller.subtitleAppearance
        next.delaySeconds = min(10, max(-10, ((next.delaySeconds + by) * 10).rounded() / 10))
        controller.applySubtitleAppearance(next)
    }

    /// A setting's label and its control beside it, or under it when the column is too narrow for both.
    private func row<Control: View>(_ label: String, @ViewBuilder control: () -> Control) -> some View {
        let control = control()
        let title = Text(label)
            .font(.polar(17))
            .foregroundStyle(.white.opacity(0.75))
            .lineLimit(1)
            .fixedSize()
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) {
                title
                Spacer(minLength: 8)
                control.fixedSize()
            }
            .frame(minHeight: 54)
            VStack(alignment: .leading, spacing: 2) {
                title
                    .padding(.top, 8)
                control.fixedSize()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.bottom, 4)
        }
        .padding(.trailing, 4)
    }

    private func stepper(_ label: String, value: String, minus: (() -> Void)?, plus: (() -> Void)?) -> some View {
        row(label) {
            HStack(spacing: 6) {
                stepButton("minus", label: "Less \(label.lowercased())", action: minus)
                Text(value)
                    .font(.polar(16, weight: .bold).monospacedDigit())
                    .foregroundStyle(.white)
                    .frame(minWidth: 64)
                    .contentTransition(.numericText())
                    .animation(.snappy(duration: 0.2), value: value)
                stepButton("plus", label: "More \(label.lowercased())", action: plus)
            }
        }
        .accessibilityElement(children: .contain)
    }

    private func stepButton(_ icon: String, label: String, action: (() -> Void)?) -> some View {
        Button { action?() } label: {
            Image(systemName: icon)
                .font(.polar(13, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 32, height: 32)
                .overlay(Circle().strokeBorder(Color.white.opacity(0.4), lineWidth: 1.2))
                .frame(width: 44, height: 44)
                .contentShape(Circle())
        }
        .buttonStyle(PosterPressStyle())
        .disabled(action == nil)
        .opacity(action == nil ? 0.3 : 1)
        .accessibilityLabel(label)
    }

    private func swatches(_ options: [(String, String)], selected: String, pick: @escaping (String) -> Void) -> some View {
        HStack(spacing: 10) {
            ForEach(options, id: \.0) { hex, name in
                let on = hex.caseInsensitiveCompare(selected) == .orderedSame
                Button { pick(hex) } label: {
                    Circle()
                        .fill(Color(polarHex: hex))
                        .frame(width: 26, height: 26)
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.25), lineWidth: 0.75))
                        .padding(3)
                        .overlay(Circle().strokeBorder(Color.white, lineWidth: on ? 2 : 0))
                        .frame(width: 36, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PosterPressStyle())
                .accessibilityLabel(name)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
        .animation(.spring(duration: 0.25, bounce: 0.2), value: selected)
    }

    private func chips<V: Hashable>(_ options: [(V, String)], selected: V, pick: @escaping (V) -> Void) -> some View {
        HStack(spacing: 6) {
            ForEach(options, id: \.0) { value, name in
                let on = value == selected
                Button { pick(value) } label: {
                    Text(name)
                        .font(.polar(14, weight: .semibold))
                        .foregroundStyle(on ? .black : .white.opacity(0.85))
                        .padding(.horizontal, 11)
                        .frame(height: 32)
                        .background(on ? Color.white : Color.white.opacity(0.12), in: Capsule())
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PosterPressStyle())
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
        .animation(.spring(duration: 0.25, bounce: 0), value: selected)
    }
}

/// A line drawn as subtitles will be: their font, size, colour, opacity, outline and background box.
private struct SubtitlePreview: View {
    let style: PolarSettingsDocument

    var body: some View {
        let size = 17 * Double(style.subtitleSize) / 100
        let outline: CGFloat = ["thin": 0.8, "medium": 1.3, "thick": 1.9][style.subtitleOutline] ?? 0
        let ink = Color(polarHex: style.subtitleOutlineColor)
        ZStack {
            LinearGradient(colors: [Color(white: 0.22), Color(white: 0.1)], startPoint: .top, endPoint: .bottom)
            Text("Subtitles will look like this.")
                .font(font(size: size))
                .foregroundStyle(Color(polarHex: style.subtitleColor).opacity(Double(style.subtitleOpacity) / 100))
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: outline, y: 0)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: -outline, y: 0)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: 0, y: outline)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: 0, y: -outline)
                .shadow(color: .black.opacity(outline > 0 || style.subtitleBackground > 0 ? 0.6 : 0), radius: 1, y: 1)
                .padding(.horizontal, style.subtitleBackground > 0 ? 8 : 0)
                .padding(.vertical, style.subtitleBackground > 0 ? 3 : 0)
                .background(Color.black.opacity(Double(style.subtitleBackground) / 100), in: RoundedRectangle(cornerRadius: 3))
                .multilineTextAlignment(.center)
                .frame(maxHeight: .infinity, alignment: .bottom)
                .padding(.bottom, 12 + CGFloat(style.subtitleRaise) * 0.9)
                .padding(.horizontal, 12)
        }
        .frame(height: 118)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(Color.white.opacity(0.1), lineWidth: 0.75))
        .animation(.spring(duration: 0.3, bounce: 0), value: style)
        .accessibilityHidden(true)
    }

    private func font(size: Double) -> Font {
        if style.subtitleFontFromSubtitles || PlayerPreferences.platformDefaultFonts.contains(style.subtitleFont) {
            return .custom("Helvetica Neue", size: size).weight(.semibold)
        }
        return .custom(style.subtitleFont, size: size)
    }
}

// MARK: - Options

/// Sound and picture (`Options` in the player's top bar), and switching to another source.
struct PlayerOptionsPanel: View {
    @Bindable var controller: PolarPlayerController
    let onSwitchSource: () -> Void
    let onClose: () -> Void

    var body: some View {
        PlayerPanelShell(title: nil, onClose: onClose) {
            GeometryReader { geo in
                let wide = geo.size.width > 600
                ScrollView(showsIndicators: false) {
                    let columns = wide ? [GridItem(.flexible(), spacing: 40, alignment: .top), GridItem(.flexible(), spacing: 40, alignment: .top)] : [GridItem(.flexible())]
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 26) {
                        section("Sound") {
                            toggleRow("Dialogue Boost", detail: "Lifts voices over music and effects", on: tune(\.dialogueBoost))
                            toggleRow("Volume Leveling", detail: "Evens out loud and quiet scenes", on: tune(\.volumeLeveling))
                            choiceRow("Dynamic Range", options: [("Pure", PlayerDrcProfile.pure), ("Living Room", .livingRoom), ("Late Night", .lateNight)], value: tune(\.drcProfile))
                        }
                        section("Picture") {
                            toggleRow("Zoom to Fill", detail: "Fills the screen, cropping the edges", on: tune(\.zoomFill))
                            choiceRow("Deband", options: [("Off", PlayerDebandMode.off), ("Auto", .auto), ("On", .on)], value: tune(\.deband))
                            Button(action: onSwitchSource) {
                                HStack {
                                    Image(systemName: "square.stack.3d.up")
                                    Text("Switch Source")
                                    Spacer()
                                    Image(systemName: "chevron.right").font(.polar(13, weight: .bold)).opacity(0.5)
                                }
                                .font(.polar(17, weight: .medium))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 14)
                                .frame(height: 52)
                                .background(Color.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .frame(maxWidth: 760)
                    .padding(.horizontal, 28)
                    .padding(.top, 22)
                    .padding(.bottom, 30)
                    .frame(maxWidth: .infinity)
                }
                .frame(width: geo.size.width, height: geo.size.height)
            }
        }
    }

    private func tune<T>(_ keyPath: WritableKeyPath<PlayerTuneState, T>) -> Binding<T> {
        Binding(
            get: { controller.tune[keyPath: keyPath] },
            set: { val in
                var next = controller.tune
                next[keyPath: keyPath] = val
                controller.applyTune(next)
            }
        )
    }

    private func section<Rows: View>(_ title: String, @ViewBuilder rows: () -> Rows) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title)
                .font(.polar(22, weight: .bold))
                .foregroundStyle(.white)
            rows()
        }
    }

    private func toggleRow(_ label: String, detail: String, on: Binding<Bool>) -> some View {
        Toggle(isOn: on) {
            VStack(alignment: .leading, spacing: 2) {
                Text(label).font(.polar(17, weight: .medium)).foregroundStyle(.white)
                Text(detail).font(.polar(13)).foregroundStyle(.white.opacity(0.5))
            }
        }
        .tint(PolarColors.accent)
        .padding(.horizontal, 14)
        .frame(minHeight: 60)
        .background(Color.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func choiceRow<T: Hashable>(_ label: String, options: [(String, T)], value: Binding<T>) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(label).font(.polar(17, weight: .medium)).foregroundStyle(.white)
            Picker(label, selection: value) {
                ForEach(options, id: \.1) { name, v in Text(name).tag(v) }
            }
            .pickerStyle(.segmented)
        }
        .padding(14)
        .background(Color.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }
}

// MARK: - Swipe HUD

/// The screen's brightness or the volume while a finger swipes one side of the picture (`BrightnessHud.tsx`,
/// `VolumeHud.tsx`): a tall frosted pill at that edge, filled to the level, shown while held and a moment after.
struct LevelHudPill: View {
    enum Side { case left, right }
    let side: Side
    let level: Double
    let icon: String

    var body: some View {
        ZStack(alignment: .bottom) {
            Capsule().fill(.ultraThinMaterial)
            Capsule().fill(Color.black.opacity(0.25))
            Rectangle()
                .fill(Color.white)
                .frame(height: 150 * max(0, min(1, level)))
            Image(systemName: icon)
                .font(.polar(18, weight: .semibold))
                .foregroundStyle(level > 0.15 ? Color.black.opacity(0.8) : .white)
                .padding(.bottom, 12)
        }
        .frame(width: 46, height: 150)
        .clipShape(Capsule())
        .animation(.spring(duration: 0.35, bounce: 0), value: level)
        .accessibilityElement()
        .accessibilityLabel(side == .left ? "Brightness" : "Volume")
        .accessibilityValue("\(Int((level * 100).rounded()))%")
    }
}
