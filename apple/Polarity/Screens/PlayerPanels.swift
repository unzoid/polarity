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
                    Color.black.opacity(0.94)
                } else {
                    ZStack {
                        Rectangle().fill(.ultraThinMaterial)
                        Color.black.opacity(0.78)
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
                    .font(.polar(16, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 34, height: 34)
                    .background(Color.black.opacity(0.55), in: Circle())
                    .overlay(Circle().strokeBorder(Color.white.opacity(0.14), lineWidth: 0.75))
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .padding(.top, 8)
            .padding(.trailing, 14)
            .accessibilityLabel("Close")
        }
        .onAppear {
            if reduceMotion {
                shown = true
            } else {
                withAnimation(.spring(duration: 0.45, bounce: 0)) { shown = true }
            }
        }
    }
}

// MARK: - Speed

/// Playback speed (0.25x–3x): a sheet that rises over the foot of the picture (the video and the
/// top of the controls stay in view), a thin track filled white up to a white capsule knob, the speeds under it,
/// the chosen one bold with "Normal" beneath 1x, and a close beside the track. Tap or drag; it snaps to a speed.
struct PlayerSpeedSheet: View {
    @Bindable var controller: PolarPlayerController
    let onClose: () -> Void

    static let speeds: [Double] = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 2.5, 3]

    var body: some View {
        GeometryReader { geo in
            let wide = geo.size.width > 600
            let trackWidth = wide ? min(geo.size.width * 0.72, 680) : max(240, geo.size.width - 72)
            VStack(spacing: 0) {
                Spacer(minLength: 0)
                ZStack(alignment: .top) {
                    LinearGradient(
                        colors: [Color(red: 0.051, green: 0.051, blue: 0.059), Color(red: 0.020, green: 0.020, blue: 0.027)],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                    .opacity(0.98)
                    .clipShape(UnevenRoundedRectangle(topLeadingRadius: 18, topTrailingRadius: 18, style: .continuous))
                    .overlay(
                        UnevenRoundedRectangle(topLeadingRadius: 18, topTrailingRadius: 18, style: .continuous)
                            .strokeBorder(Color.white.opacity(0.10), lineWidth: 0.75)
                    )
                    .ignoresSafeArea(edges: [.bottom, .horizontal])

                    VStack(spacing: 4) {
                        HStack {
                            Text("Playback Speed")
                                .font(.polar(14, weight: .semibold))
                                .foregroundStyle(.white.opacity(0.7))
                            Spacer()
                            if abs(controller.speed - 1.0) > 0.01 {
                                Button {
                                    controller.setSpeed(1.0)
                                } label: {
                                    Text("Reset 1x")
                                        .font(.polar(13, weight: .semibold))
                                        .foregroundStyle(.white)
                                        .padding(.horizontal, 12)
                                        .frame(minHeight: 32)
                                        .background(Color.white.opacity(0.14), in: Capsule())
                                        .frame(minHeight: 44)
                                        .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                            }
                            Button(action: onClose) {
                                Image(systemName: "xmark")
                                    .font(.polar(18, weight: .medium))
                                    .foregroundStyle(.white)
                                    .frame(width: 44, height: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Close playback speed")
                        }
                        .padding(.horizontal, wide ? max(24, (geo.size.width - trackWidth) / 2) : 16)
                        .padding(.top, 8)

                        SpeedTrack(speeds: Self.speeds, value: controller.speed, compact: !wide) {
                            controller.setSpeed($0)
                        }
                        .frame(width: trackWidth)
                    }
                    .padding(.bottom, 12)
                }
                .frame(minHeight: 158, maxHeight: min(176, geo.size.height * 0.44))
            }
        }
    }
}

/// The speed track itself (the knob rides the white fill's end; labels sit under each stop).
struct SpeedTrack: View {
    let speeds: [Double]
    let value: Double
    var compact: Bool = false
    let onChange: (Double) -> Void

    @Environment(\.motionReduced) private var reduceMotion
    @State private var dragging = false

    private var index: Int {
        var best = speeds.firstIndex(of: 1) ?? 0
        var bestDist = Double.infinity
        for (i, s) in speeds.enumerated() {
            let d = abs(s - value)
            if d < bestDist {
                bestDist = d
                best = i
            }
        }
        return best
    }

    var body: some View {
        GeometryReader { geo in
            let inset: CGFloat = compact ? 16 : 20
            let run = max(1, geo.size.width - inset * 2)
            let last = max(speeds.count - 1, 1)
            let x: (Int) -> CGFloat = { inset + run * CGFloat($0) / CGFloat(last) }
            ZStack(alignment: .topLeading) {
                // Track and fill.
                Capsule().fill(Color.white.opacity(0.28))
                    .frame(width: run, height: 4)
                    .position(x: inset + run / 2, y: 16)
                Capsule().fill(Color.white)
                    .frame(width: max(0, x(index) - inset), height: 4)
                    .position(x: inset + (x(index) - inset) / 2, y: 16)

                // Stop dots
                ForEach(Array(speeds.enumerated()), id: \.offset) { i, _ in
                    Circle()
                        .fill(i <= index ? Color.white : Color.white.opacity(0.45))
                        .frame(width: 6, height: 6)
                        .position(x: x(i), y: 16)
                }

                // Knob.
                Capsule().fill(Color.white)
                    .frame(width: dragging ? 38 : 34, height: dragging ? 28 : 24)
                    .shadow(color: .black.opacity(0.28), radius: 3, y: 1)
                    .position(x: x(index), y: 16)

                // Labels.
                ForEach(Array(speeds.enumerated()), id: \.offset) { i, s in
                    let isSelected = i == index
                    let showLabel = !compact || isSelected || s == 0.25 || s == 0.5 || s == 1 || s == 1.5 || s == 2 || s == 3
                    if showLabel {
                        VStack(spacing: 4) {
                            Text(formatSpeed(s))
                                .font(.polar(compact ? (isSelected ? 14 : 11.5) : (isSelected ? 16 : 14), weight: isSelected ? .bold : .regular).monospacedDigit())
                                .foregroundStyle(isSelected ? .white : .white.opacity(0.55))
                            if s == 1 {
                                Text("Normal")
                                    .font(.polar(compact ? 11 : 13, weight: .regular))
                                    .foregroundStyle(.white.opacity(isSelected ? 0.95 : 0.5))
                            }
                        }
                        .fixedSize()
                        .position(x: x(i), y: 52 + (s == 1 ? 9 : 0))
                    }
                }
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { g in
                        dragging = true
                        let p = min(1, max(0, (g.location.x - inset) / run))
                        let i = Int((p * CGFloat(last)).rounded())
                        if abs(speeds[i] - value) > 0.001 { onChange(speeds[i]) }
                    }
                    .onEnded { _ in dragging = false }
            )
            .animation(reduceMotion ? nil : .spring(duration: 0.28, bounce: 0.05), value: index)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: dragging)
        }
        .frame(height: 90)
        .sensoryFeedback(.selection, trigger: index)
        .accessibilityElement()
        .accessibilityLabel("Playback speed")
        .accessibilityValue(value == 1 ? "Normal" : formatSpeed(value))
        .accessibilityAdjustableAction { dir in
            let i = dir == .increment ? min(speeds.count - 1, index + 1) : max(0, index - 1)
            onChange(speeds[i])
        }
    }

    private func formatSpeed(_ s: Double) -> String {
        if s == s.rounded() {
            return "\(Int(s))x"
        }
        return String(format: "%gx", s)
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
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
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
        let base = PlayerPreferences.base(code)
        return preferred.contains(base)
    }

    var body: some View {
        GeometryReader { geo in
            let wide = geo.size.width > 600
            ZStack(alignment: .topTrailing) {
                Group {
                    if reduceTransparency {
                        Color.black.opacity(0.94)
                    } else {
                        ZStack {
                            Rectangle().fill(.ultraThinMaterial)
                            Color.black.opacity(0.78)
                        }
                    }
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
                        .padding(.leading, max(28, geo.size.width * 0.08))
                        .padding(.trailing, 76)
                    } else {
                        VStack(alignment: .leading, spacing: 18) {
                            HStack(spacing: 26) {
                                tabHeading("Audio", index: 0)
                                tabHeading("Subtitles", index: 1)
                            }
                            .padding(.top, 6)
                            list { if tab == 0 { audioRows } else { subtitleRows } }
                        }
                        .padding(.leading, 24)
                        .padding(.trailing, 20)
                    }
                }
                .padding(.top, 24)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .opacity(shown ? 1 : 0)
                .offset(y: shown || reduceMotion ? 0 : 10)

                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.polar(22, weight: .light))
                        .foregroundStyle(.white)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.top, 10)
                .padding(.trailing, 14)
                .accessibilityLabel("Close")
            }
        }
        .onAppear {
            if reduceMotion {
                shown = true
            } else {
                withAnimation(.spring(duration: 0.4, bounce: 0)) { shown = true }
            }
        }
    }

    private func tabHeading(_ title: String, index: Int) -> some View {
        Button {
            if reduceMotion {
                tab = index
            } else {
                withAnimation(.easeOut(duration: 0.18)) { tab = index }
            }
        } label: {
            Text(title)
                .font(.polar(24, weight: .bold))
                .foregroundStyle(tab == index ? .white : .white.opacity(0.4))
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(tab == index ? .isSelected : [])
    }

    private func column<Rows: View>(heading: String, active: Bool, @ViewBuilder rows: () -> Rows) -> some View {
        VStack(alignment: .leading, spacing: 18) {
            Text(heading)
                .font(.polar(24, weight: .bold))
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
                TrackRow(
                    label: t.label,
                    detail: t.detailBadges.isEmpty ? nil : t.detailBadges.joined(separator: " · "),
                    selected: t.selected
                ) {
                    controller.selectAudioTrack(t)
                }
            }
            if !rest.isEmpty {
                TrackDivider()
                ForEach(rest) { t in
                    TrackRow(
                        label: t.label,
                        detail: t.detailBadges.isEmpty ? nil : t.detailBadges.joined(separator: " · "),
                        selected: t.selected
                    ) {
                        controller.selectAudioTrack(t)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var subtitleRows: some View {
        if styling {
            TrackRow(label: "Subtitles", icon: "chevron.left", selected: false) {
                if reduceMotion {
                    styling = false
                } else {
                    withAnimation(.easeOut(duration: 0.2)) { styling = false }
                }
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
            let noneSelected = subtitleTracks.allSatisfy { !$0.selected } && controller.selectedExternalSubtitleURL == nil
            TrackRow(label: "Off", selected: noneSelected) {
                controller.selectSubtitleTrack(nil)
            }
            ForEach(first) { t in
                TrackRow(
                    label: t.label,
                    detail: t.detailBadges.isEmpty ? nil : t.detailBadges.joined(separator: " · "),
                    selected: t.selected
                ) {
                    controller.selectSubtitleTrack(t)
                }
            }
            if !rest.isEmpty {
                TrackDivider()
                ForEach(rest) { t in
                    TrackRow(
                        label: t.label,
                        detail: t.detailBadges.isEmpty ? nil : t.detailBadges.joined(separator: " · "),
                        selected: t.selected
                    ) {
                        controller.selectSubtitleTrack(t)
                    }
                }
            }
            if !controller.externalSubtitles.isEmpty && controller.engineKind == .libmpv {
                TrackDivider()
                Text("ONLINE SUBTITLES")
                    .font(.polar(11, weight: .bold))
                    .tracking(0.8)
                    .foregroundStyle(.white.opacity(0.45))
                    .padding(.leading, 40)
                    .padding(.bottom, 6)
                ForEach(controller.externalSubtitles, id: \.url) { sub in
                    let isSelected = controller.selectedExternalSubtitleURL == sub.url
                    TrackRow(label: languageName(sub.lang), detail: sub.addon, selected: isSelected) {
                        controller.selectExternalSubtitle(sub)
                    }
                }
            }
            if controller.engineKind == .libmpv {
                TrackDivider()
                let delayDetail: String? = abs(controller.subtitleAppearance.delaySeconds) > 0.01
                    ? String(format: "Delay %+.1fs", controller.subtitleAppearance.delaySeconds)
                    : nil
                TrackRow(label: "Subtitle Style & Sync", detail: delayDetail, icon: "textformat.size", selected: false) {
                    if reduceMotion {
                        styling = true
                    } else {
                        withAnimation(.easeOut(duration: 0.2)) { styling = true }
                    }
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
                        .font(.polar(17, weight: selected ? .bold : .regular))
                        .lineLimit(1)
                    if let detail {
                        Text(detail)
                            .font(.polar(13))
                            .foregroundStyle(.white.opacity(0.45))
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

    @Environment(\.motionReduced) private var reduceMotion
    private var style: PolarSettingsDocument { model.settings }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SubtitlePreview(style: style)
                .padding(.bottom, 14)

            stepper("Delay", value: String(format: "%+.1fs", controller.subtitleAppearance.delaySeconds),
                    minus: { delay(-0.1) }, plus: { delay(0.1) },
                    reset: abs(controller.subtitleAppearance.delaySeconds) > 0.01 ? { resetDelay() } : nil)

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
                    .font(.polar(15, weight: .semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 44)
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
        }
        .animation(reduceMotion ? nil : .spring(duration: 0.3, bounce: 0), value: style.subtitleOutline)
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

    private func resetDelay() {
        var next = controller.subtitleAppearance
        next.delaySeconds = 0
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

    private func stepper(
        _ label: String,
        value: String,
        minus: (() -> Void)?,
        plus: (() -> Void)?,
        reset: (() -> Void)? = nil
    ) -> some View {
        row(label) {
            HStack(spacing: 4) {
                if let reset {
                    Button(action: reset) {
                        Image(systemName: "arrow.counterclockwise")
                            .font(.polar(12, weight: .semibold))
                            .foregroundStyle(.white.opacity(0.75))
                            .frame(width: 44, height: 44)
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Reset \(label.lowercased())")
                }
                stepButton("minus", label: "Less \(label.lowercased())", action: minus)
                Text(value)
                    .font(.polar(16, weight: .bold).monospacedDigit())
                    .foregroundStyle(.white)
                    .frame(minWidth: 64)
                    .contentTransition(.numericText())
                    .animation(reduceMotion ? nil : .snappy(duration: 0.2), value: value)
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
        HStack(spacing: 4) {
            ForEach(options, id: \.0) { hex, name in
                let on = hex.caseInsensitiveCompare(selected) == .orderedSame
                Button { pick(hex) } label: {
                    Circle()
                        .fill(Color(polarHex: hex))
                        .frame(width: 26, height: 26)
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.25), lineWidth: 0.75))
                        .padding(3)
                        .overlay(Circle().strokeBorder(Color.white, lineWidth: on ? 2 : 0))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PosterPressStyle())
                .accessibilityLabel(name)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
        .animation(reduceMotion ? nil : .spring(duration: 0.25, bounce: 0.2), value: selected)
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
        .animation(reduceMotion ? nil : .spring(duration: 0.25, bounce: 0), value: selected)
    }
}

/// A line drawn as subtitles will be: their font, size, colour, opacity, outline and background box.
private struct SubtitlePreview: View {
    let style: PolarSettingsDocument

    @Environment(\.motionReduced) private var reduceMotion

    var body: some View {
        let size = 17 * Double(style.subtitleSize) / 100
        let outline: CGFloat = ["thin": 0.8, "medium": 1.3, "thick": 1.9][style.subtitleOutline] ?? 0
        let ink = Color(polarHex: style.subtitleOutlineColor)
        ZStack {
            LinearGradient(colors: [Color(white: 0.08), Color(white: 0.03)], startPoint: .top, endPoint: .bottom)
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
        .animation(reduceMotion ? nil : .spring(duration: 0.3, bounce: 0), value: style)
        .accessibilityHidden(true)
    }

    private func font(size: Double) -> Font {
        if style.subtitleFontFromSubtitles || PlayerPreferences.platformDefaultFonts.contains(style.subtitleFont) {
            return .custom("Helvetica Neue", size: size).weight(.semibold)
        }
        if style.subtitleFont == "OpenDyslexic" {
            return .custom(PolarFont.openDyslexicFaceName(bold: false), size: size)
        }
        if style.subtitleFont == "Polarity Sans" {
            return .custom(PolarFont.faceName(for: .regular), size: size)
        }
        return .custom(style.subtitleFont, size: size)
    }
}

// MARK: - Options

/// Sound, picture, sleep timer, stats-for-nerds, and switching to another source.
struct PlayerOptionsPanel: View {
    @Bindable var controller: PolarPlayerController
    @Binding var showStats: Bool
    let onSwitchSource: () -> Void
    let onClose: () -> Void

    @Environment(\.polarAccent) private var accentColor

    var body: some View {
        PlayerPanelShell(title: nil, onClose: onClose) {
            GeometryReader { geo in
                let wide = geo.size.width > 640
                ScrollView(showsIndicators: false) {
                    Group {
                        if wide {
                            HStack(alignment: .top, spacing: 28) {
                                VStack(alignment: .leading, spacing: 24) {
                                    if controller.engineKind == .libmpv {
                                        soundSection
                                    }
                                    toolsSection
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)

                                VStack(alignment: .leading, spacing: 24) {
                                    pictureSection
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                        } else {
                            VStack(alignment: .leading, spacing: 24) {
                                if controller.engineKind == .libmpv {
                                    soundSection
                                }
                                pictureSection
                                toolsSection
                            }
                        }
                    }
                    .frame(maxWidth: 840)
                    .padding(.horizontal, 24)
                    .padding(.top, 52)
                    .padding(.bottom, max(44, geo.safeAreaInsets.bottom + 32))
                    .frame(maxWidth: .infinity)
                }
                .frame(width: geo.size.width, height: geo.size.height)
            }
        }
    }

    private var soundSection: some View {
        section("Sound") {
            toggleRow("Dialogue Boost", detail: "Lifts voices over music and effects", on: tune(\.dialogueBoost))
            toggleRow("Volume Leveling", detail: "Evens out loud and quiet scenes", on: tune(\.volumeLeveling))
            choiceRow(
                "Dynamic Range",
                options: [("Pure", PlayerDrcProfile.pure), ("Living Room", .livingRoom), ("Late Night", .lateNight)],
                value: tune(\.drcProfile)
            )
            if controller.engineKind == .libmpv {
                audioDelayRow
            }
        }
    }

    private var pictureSection: some View {
        section("Picture") {
            aspectRatioRow
            if controller.engineKind == .libmpv {
                toggleRow("Deinterlace", detail: "Smooths interlaced broadcast video", on: tune(\.deinterlace))
                choiceRow(
                    "HDR Output",
                    options: [("Auto", VideoHdrMode.auto), ("HDR", .hdr), ("SDR", .sdr)],
                    value: tune(\.hdrMode)
                )
                choiceRow(
                    "Deband",
                    options: [("Off", PlayerDebandMode.off), ("Auto", .auto), ("On", .on)],
                    value: tune(\.deband)
                )
                toggleRow("Hardware Decoding", detail: "VideoToolbox GPU acceleration", on: tune(\.hwdec))
                choiceRow(
                    "Read-Ahead Buffer",
                    options: PlayerBufferPreset.allCases.map { ($0.label, $0) },
                    value: tune(\.bufferPreset)
                )
            }
        }
    }

    private var toolsSection: some View {
        section("Playback & Tools") {
            sleepTimerRow
            toggleRow("Stats for Nerds", detail: "Live codec, FPS, cache & sync telemetry", on: $showStats)
            Button(action: onSwitchSource) {
                HStack {
                    Image(systemName: "square.stack.3d.up")
                    Text("Switch Source")
                    Spacer()
                    Image(systemName: "chevron.right").font(.polar(13, weight: .bold)).opacity(0.5)
                }
                .font(.polar(16, weight: .medium))
                .foregroundStyle(.white)
                .padding(.horizontal, 14)
                .frame(minHeight: 54)
                .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            }
            .buttonStyle(.plain)
        }
    }

    private var aspectRatioRow: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Aspect & Zoom")
                    .font(.polar(16, weight: .medium))
                    .foregroundStyle(.white)
                Spacer()
                Text(controller.tune.aspectMode.label)
                    .font(.polar(13, weight: .semibold))
                    .foregroundStyle(.white.opacity(0.6))
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    let modes: [VideoAspectMode] = controller.engineKind == .libmpv
                        ? VideoAspectMode.allCases
                        : [.fit, .fill, .stretch]
                    ForEach(modes) { mode in
                        let selected = controller.tune.aspectMode == mode || (mode == .fit && controller.tune.aspectMode == .auto && controller.engineKind == .avPlayer)
                        Button {
                            var next = controller.tune
                            next.aspectMode = mode
                            next.zoomFill = (mode == .fill)
                            controller.applyTune(next)
                        } label: {
                            Text(mode.label)
                                .font(.polar(13.5, weight: .semibold))
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                                .foregroundStyle(selected ? .black : .white.opacity(0.88))
                                .padding(.horizontal, 13)
                                .frame(minHeight: 34)
                                .background(selected ? Color.white : Color.white.opacity(0.12), in: Capsule())
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
                .padding(.trailing, 4)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private var audioDelayRow: some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Audio Sync")
                    .font(.polar(16, weight: .medium))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Text("Shift audio timing")
                    .font(.polar(12.5))
                    .foregroundStyle(.white.opacity(0.5))
                    .lineLimit(1)
            }
            Spacer(minLength: 4)
            HStack(spacing: 2) {
                if abs(controller.tune.audioDelaySeconds) > 0.005 {
                    Button {
                        var next = controller.tune
                        next.audioDelaySeconds = 0
                        controller.applyTune(next)
                    } label: {
                        Image(systemName: "arrow.counterclockwise")
                            .font(.polar(12, weight: .semibold))
                            .foregroundStyle(.white.opacity(0.75))
                            .frame(width: 44, height: 44)
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Reset audio sync")
                }
                Button {
                    adjustAudioDelay(-0.05)
                } label: {
                    Image(systemName: "minus")
                        .font(.polar(13, weight: .semibold))
                        .foregroundStyle(.white)
                        .frame(width: 30, height: 30)
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.35), lineWidth: 1))
                        .frame(width: 44, height: 44)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Decrease audio delay")

                Text(String(format: "%+.2fs", controller.tune.audioDelaySeconds))
                    .font(.polar(14, weight: .bold).monospacedDigit())
                    .foregroundStyle(.white)
                    .fixedSize()
                    .frame(minWidth: 54)

                Button {
                    adjustAudioDelay(0.05)
                } label: {
                    Image(systemName: "plus")
                        .font(.polar(13, weight: .semibold))
                        .foregroundStyle(.white)
                        .frame(width: 30, height: 30)
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.35), lineWidth: 1))
                        .frame(width: 44, height: 44)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Increase audio delay")
            }
            .layoutPriority(1)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 60)
        .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private var sleepTimerRow: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Label("Sleep Timer", systemImage: "moon.zzz")
                    .font(.polar(16, weight: .medium))
                    .foregroundStyle(.white)
                Spacer()
                if let rem = controller.sleepTimerRemainingSeconds, controller.sleepTimerChoice != .off {
                    Text(PlaybackTimeFormat.clock(Double(rem)))
                        .font(.polar(13, weight: .bold).monospacedDigit())
                        .foregroundStyle(.white.opacity(0.85))
                }
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(SleepTimerChoice.allCases) { choice in
                        let selected = controller.sleepTimerChoice == choice
                        Button {
                            controller.setSleepTimer(choice)
                        } label: {
                            Text(choice.label)
                                .font(.polar(13, weight: .semibold))
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                                .foregroundStyle(selected ? .black : .white.opacity(0.88))
                                .padding(.horizontal, 12)
                                .frame(minHeight: 34)
                                .background(selected ? Color.white : Color.white.opacity(0.12), in: Capsule())
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
                .padding(.trailing, 4)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func adjustAudioDelay(_ delta: Double) {
        var next = controller.tune
        next.audioDelaySeconds = min(2.0, max(-2.0, ((next.audioDelaySeconds + delta) * 20).rounded() / 20))
        controller.applyTune(next)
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
                .font(.polar(20, weight: .bold))
                .foregroundStyle(.white)
            rows()
        }
    }

    private func toggleRow(_ label: String, detail: String, on: Binding<Bool>) -> some View {
        Toggle(isOn: on) {
            VStack(alignment: .leading, spacing: 2) {
                Text(label).font(.polar(16, weight: .medium)).foregroundStyle(.white)
                Text(detail).font(.polar(12.5)).foregroundStyle(.white.opacity(0.5))
            }
        }
        .tint(accentColor)
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .frame(minHeight: 58)
        .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func choiceRow<T: Hashable>(_ label: String, options: [(String, T)], value: Binding<T>) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(label)
                .font(.polar(16, weight: .medium))
                .foregroundStyle(.white)
            HStack(spacing: 4) {
                ForEach(options, id: \.1) { name, option in
                    let selected = value.wrappedValue == option
                    Button {
                        value.wrappedValue = option
                    } label: {
                        Text(name)
                            .font(.polar(13.5, weight: .semibold))
                            .lineLimit(1)
                            .minimumScaleFactor(0.82)
                            .foregroundStyle(selected ? .black : .white.opacity(0.85))
                            .frame(maxWidth: .infinity, minHeight: 34)
                            .background(selected ? Color.white : Color.clear, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(selected ? .isSelected : [])
                }
            }
            .padding(3)
            .background(Color.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .padding(14)
        .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }
}

// MARK: - Stats for Nerds HUD

/// Compact live technical telemetry overlay polled once per second while open.
struct PlayerStatsHudView: View {
    let stats: PlayerStatsSnapshot
    let onClose: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                Text("STATS FOR NERDS")
                    .font(.system(size: 10.5, weight: .bold, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.7))
                Spacer(minLength: 12)
                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.system(size: 11, weight: .bold))
                        .foregroundStyle(.white.opacity(0.85))
                        .frame(width: 28, height: 28)
                        .background(Color.white.opacity(0.14), in: Circle())
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(-8)
                .accessibilityLabel("Close Stats for Nerds")
            }

            statRow("Engine", "\(stats.engine.rawValue)\(stats.container.map { " · \($0)" } ?? "")")
            if let source = stats.sourceLabel {
                statRow("Source", source)
            }
            if let video = videoLine {
                statRow("Video", video)
            }
            if let color = colorLine {
                statRow("Color", color)
            }
            if let hw = stats.hwdec {
                statRow("Decode", hw)
            }
            if let audio = audioLine {
                statRow("Audio", audio)
            }
            statRow("Cache", String(format: "%.1fs ahead · %.2fx", stats.cacheSeconds ?? 0, stats.speed))
            statRow(
                "Drops",
                "VO \(stats.droppedFrames) · Dec \(stats.decoderDroppedFrames)"
                    + (stats.avSyncMs.map { String(format: " · Sync %+.0fms", $0) } ?? "")
            )
        }
        .padding(12)
        .frame(maxWidth: 320, alignment: .leading)
        .background(Color.black.opacity(0.76), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.white.opacity(0.16), lineWidth: 0.75)
        )
    }

    private var videoLine: String? {
        let parts: [String] = [
            stats.videoCodec?.uppercased(),
            stats.resolution,
            stats.fps,
            stats.videoBitrateKbps.map { "\($0) kbps" },
        ].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private var colorLine: String? {
        let parts: [String] = [stats.pixelFormat, stats.colorSpace].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private var audioLine: String? {
        let parts: [String] = [
            stats.audioCodec?.uppercased(),
            stats.audioChannels,
            stats.audioSampleRateHz.map { "\($0 / 1000) kHz" },
            stats.audioBitrateKbps.map { "\($0) kbps" },
        ].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func statRow(_ key: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(key)
                .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                .foregroundStyle(.white.opacity(0.55))
                .frame(width: 48, alignment: .leading)
            Text(value)
                .font(.system(size: 11, weight: .medium, design: .monospaced))
                .foregroundStyle(.white.opacity(0.95))
                .lineLimit(1)
                .truncationMode(.tail)
        }
    }
}

// MARK: - Netflix Ultra-Slim Brightness & Volume Bar

/// Netflix-styled ultra-slim vertical brightness / volume indicator (`IMG_3003.PNG`):
/// an outlined icon directly above a 4.5pt white-filled rounded track with zero borders or percent bubble.
/// Supports direct dragging inside an invisible 44pt touch rail when `onDrag` is provided.
struct NetflixVerticalLevelBar: View {
    enum Side { case left, right }
    let side: Side
    let level: Double
    let icon: String
    var trackHeight: CGFloat = 134
    var onDrag: ((Double) -> Void)? = nil
    var onDragStateChanged: ((Bool) -> Void)? = nil

    @Environment(\.motionReduced) private var reduceMotion
    @State private var isDragging = false

    private var clampedLevel: Double {
        min(max(level, 0.0), 1.0)
    }

    var body: some View {
        VStack(spacing: 11) {
            Image(systemName: icon)
                .font(.system(size: 19.5, weight: .medium))
                .foregroundStyle(.white.opacity(0.95))
                .shadow(color: .black.opacity(0.45), radius: 3, y: 1)

            ZStack(alignment: .bottom) {
                Capsule()
                    .fill(Color.white.opacity(0.32))
                Rectangle()
                    .fill(Color.white)
                    .frame(height: trackHeight * clampedLevel)
            }
            .frame(width: 4.5, height: trackHeight)
            .clipShape(Capsule())
            .shadow(color: .black.opacity(0.35), radius: 3, y: 1)
            .animation(reduceMotion || isDragging ? nil : .easeOut(duration: 0.14), value: clampedLevel)
        }
        .frame(width: 44)
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { value in
                    guard let onDrag else { return }
                    if !isDragging {
                        isDragging = true
                        onDragStateChanged?(true)
                    }
                    // Icon (~22pt) + spacing (11pt) = 33pt above track start.
                    let trackTop: CGFloat = 33
                    let normalized = 1.0 - Double((value.location.y - trackTop) / max(trackHeight, 1))
                    onDrag(min(max(normalized, side == .left ? 0.02 : 0.0), 1.0))
                }
                .onEnded { _ in
                    if isDragging {
                        isDragging = false
                        onDragStateChanged?(false)
                    }
                },
            including: onDrag != nil ? .all : .none
        )
        .accessibilityElement()
        .accessibilityLabel(side == .left ? "Brightness" : "Volume")
        .accessibilityValue("\(Int((clampedLevel * 100).rounded()))%")
        .accessibilityAdjustableAction { dir in
            guard let onDrag else { return }
            let step = dir == .increment ? 0.1 : -0.1
            onDrag(min(max(clampedLevel + step, side == .left ? 0.02 : 0.0), 1.0))
        }
    }
}

// MARK: - Outplayer Horizontal Thumb-Swipe Seek HUD

/// Outplayer-style top-left frosted glass seek card (`IMG_2961.PNG`):
/// shows clamped delta + 3D-flipping directional arrow on the right (`0:03 →` / `0:11 ←`),
/// a 2.5pt progress bar, and target / duration timestamps below.
struct OutplayerSeekHud: View {
    let deltaSeconds: Double
    let isBackward: Bool
    let targetSeconds: Double
    let durationSeconds: Double

    @Environment(\.motionReduced) private var reduceMotion

    private var fraction: Double {
        guard durationSeconds > 0 else { return 0 }
        return min(max(targetSeconds / durationSeconds, 0), 1)
    }

    private var cardWidth: CGFloat {
        durationSeconds >= 3600 ? 156 : 128
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Text(PlaybackTimeFormat.clock(abs(deltaSeconds)))
                    .font(.polar(22, weight: .bold).monospacedDigit())
                    .foregroundStyle(.white)
                    .lineLimit(1)
                    .minimumScaleFactor(0.85)

                Image(systemName: "arrow.right")
                    .font(.system(size: 16, weight: .bold))
                    .foregroundStyle(.white)
                    .rotation3DEffect(.degrees(isBackward ? 180 : 0), axis: (x: 0, y: 1, z: 0))
                    .animation(reduceMotion ? nil : .spring(duration: 0.22, bounce: 0.12), value: isBackward)
            }

            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.white.opacity(0.28))
                    Capsule()
                        .fill(Color.white)
                        .frame(width: targetSeconds > 0 ? max(2.5, geo.size.width * CGFloat(fraction)) : 0)
                }
            }
            .frame(height: 2.5)

            HStack(spacing: 0) {
                Text(PlaybackTimeFormat.clock(targetSeconds))
                    .font(.polar(12.5, weight: .semibold).monospacedDigit())
                    .foregroundStyle(.white.opacity(0.95))
                    .lineLimit(1)
                Spacer(minLength: 8)
                Text(PlaybackTimeFormat.clock(durationSeconds))
                    .font(.polar(12.5, weight: .medium).monospacedDigit())
                    .foregroundStyle(.white.opacity(0.60))
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .frame(width: cardWidth)
        .background(Color.black.opacity(0.18), in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .polarGlass(in: RoundedRectangle(cornerRadius: 20, style: .continuous), onArtwork: true)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(isBackward ? "Seek backward \(PlaybackTimeFormat.clock(abs(deltaSeconds)))" : "Seek forward \(PlaybackTimeFormat.clock(abs(deltaSeconds)))")
        .accessibilityValue(PlaybackTimeFormat.clock(targetSeconds))
    }
}

// MARK: - Right-Docked Watch Party Side Panel

/// Sleek right-docked frosted glass Watch Party drawer matching `PlayerTracksPanel` / `PlayerOptionsPanel`:
/// keeps participant status, room code, live chat, and quick emoji reactions completely off the video & left brightness rail.
struct PlayerWatchPartyPanel: View {
    @Bindable var model: AppModel
    let currentPosition: Double
    let onOpenSettings: () -> Void
    let onClose: () -> Void

    @Environment(\.motionReduced) private var reduceMotion
    @State private var draft = ""
    @State private var copiedCode = false
    @State private var hapticCount = 0
    @FocusState private var composerFocused: Bool

    private var party: PartySnapshot? { model.watchParty.state }

    var body: some View {
        GeometryReader { geo in
            let isPortrait = geo.size.height > geo.size.width
            let drawerWidth: CGFloat = isPortrait
                ? min(geo.size.width, 420)
                : min(max(geo.size.width * 0.42, 320), 390)

            ZStack(alignment: .trailing) {
                Color.black.opacity(0.45)
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture {
                        dismissKeyboard()
                        onClose()
                    }

                if let party {
                    drawerContent(party)
                        .frame(width: drawerWidth)
                        .frame(maxHeight: .infinity)
                        .background {
                            Rectangle()
                                .fill(.ultraThinMaterial)
                                .overlay(Color.black.opacity(0.80))
                                .ignoresSafeArea()
                        }
                        .overlay(alignment: .leading) {
                            Rectangle()
                                .fill(Color.white.opacity(0.14))
                                .frame(width: 0.75)
                                .ignoresSafeArea()
                        }
                }
            }
        }
        .preferredColorScheme(.dark)
        .sensoryFeedback(.impact(flexibility: .soft), trigger: hapticCount)
        .onChange(of: model.watchParty.isInParty) { _, active in
            if !active { onClose() }
        }
    }

    private func drawerContent(_ party: PartySnapshot) -> some View {
        VStack(spacing: 0) {
            // Header
            HStack(spacing: 2) {
                HStack(spacing: 7) {
                    Circle()
                        .fill(party.status == .live ? Color.green : Color.orange)
                        .frame(width: 7, height: 7)
                    Text("Watch Party")
                        .font(.polar(17, weight: .bold))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                        .fixedSize(horizontal: true, vertical: false)
                }

                Spacer(minLength: 4)

                Button {
                    model.watchParty.setQuiet(!party.quiet)
                    hapticCount += 1
                } label: {
                    Image(systemName: party.quiet ? "bell.slash" : "bell")
                        .font(.polar(15, weight: .medium))
                        .foregroundStyle(party.quiet ? .white.opacity(0.45) : .white.opacity(0.88))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(party.quiet ? "Unmute party notifications" : "Mute party notifications")

                Button {
                    dismissKeyboard()
                    onOpenSettings()
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.polar(15, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.88))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Room settings and invites")

                Button {
                    dismissKeyboard()
                    onClose()
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(15, weight: .semibold))
                        .foregroundStyle(.white)
                        .frame(width: 32, height: 32)
                        .background(Color.white.opacity(0.12), in: Circle())
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.5))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Close Watch Party")
            }
            .padding(.horizontal, 14)
            .padding(.top, 8)
            .padding(.bottom, 6)

            // Compact participant & sync strip
            participantsStrip(party)

            // Pending join requests for host
            if party.isHost && !party.knockers.isEmpty {
                VStack(spacing: 6) {
                    ForEach(party.knockers, id: \.id) { knocker in
                        HStack(spacing: 8) {
                            ProfileAvatarView(avatarID: knocker.avatar, name: knocker.name, size: 24)
                            Text("\(knocker.name) wants to join")
                                .font(.polar(12.5, weight: .medium))
                                .foregroundStyle(.white)
                                .lineLimit(1)
                            Spacer(minLength: 4)
                            Button("Let In") {
                                model.watchParty.admit(memberId: knocker.id)
                                hapticCount += 1
                            }
                            .font(.polar(12, weight: .bold))
                            .foregroundStyle(.black)
                            .padding(.horizontal, 10)
                            .frame(minHeight: 30)
                            .background(Color.white, in: Capsule())
                            .buttonStyle(.plain)

                            Button {
                                model.watchParty.deny(memberId: knocker.id)
                                hapticCount += 1
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.polar(11, weight: .bold))
                                    .foregroundStyle(.white.opacity(0.75))
                                    .frame(width: 30, height: 30)
                                    .background(Color.white.opacity(0.12), in: Circle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Decline \(knocker.name)")
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                        .background(Color.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }
                }
                .padding(.horizontal, 14)
                .padding(.bottom, 8)
            }

            Divider().overlay(Color.white.opacity(0.10))

            // Scrollable chat log
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 8) {
                        if party.chat.isEmpty && party.notes.isEmpty {
                            VStack(spacing: 6) {
                                Image(systemName: "bubble.left.and.bubble.right")
                                    .font(.polar(22))
                                    .foregroundStyle(.white.opacity(0.32))
                                Text("No messages yet")
                                    .font(.polar(13.5, weight: .semibold))
                                    .foregroundStyle(.white.opacity(0.55))
                                Text("Send a message or tap a reaction below.")
                                    .font(.polar(12))
                                    .foregroundStyle(.white.opacity(0.38))
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.top, 36)
                        } else {
                            ForEach(party.notes.suffix(3), id: \.id) { note in
                                Text(note.system ? note.text : "\(note.authorName ?? "Someone") \(note.text)")
                                    .font(.polar(11.5, weight: .medium))
                                    .foregroundStyle(.white.opacity(0.48))
                                    .frame(maxWidth: .infinity, alignment: .center)
                                    .padding(.vertical, 2)
                            }

                            ForEach(party.chat, id: \.id) { msg in
                                let isMine = msg.from == party.me
                                HStack {
                                    if isMine { Spacer(minLength: 28) }
                                    VStack(alignment: isMine ? .trailing : .leading, spacing: 2) {
                                        if !isMine {
                                            Text(msg.authorName)
                                                .font(.polar(11, weight: .bold))
                                                .foregroundStyle(.white.opacity(0.62))
                                        }
                                        Text(msg.text)
                                            .font(.polar(13.5, weight: .regular))
                                            .foregroundStyle(.white)
                                            .fixedSize(horizontal: false, vertical: true)
                                    }
                                    .padding(.horizontal, 11)
                                    .padding(.vertical, 7)
                                    .background(
                                        isMine ? Color.white.opacity(0.18) : Color.white.opacity(0.08),
                                        in: RoundedRectangle(cornerRadius: 14, style: .continuous)
                                    )
                                    if !isMine { Spacer(minLength: 28) }
                                }
                                .id(msg.id)
                            }
                        }

                        Color.clear
                            .frame(height: 1)
                            .id("party-chat-bottom")
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 12)
                }
                .scrollDismissesKeyboard(.interactively)
                .onAppear {
                    proxy.scrollTo("party-chat-bottom", anchor: .bottom)
                }
                .onChange(of: party.chat.last?.id) { _, _ in
                    if reduceMotion {
                        proxy.scrollTo("party-chat-bottom", anchor: .bottom)
                    } else {
                        withAnimation(.easeOut(duration: 0.18)) {
                            proxy.scrollTo("party-chat-bottom", anchor: .bottom)
                        }
                    }
                }
            }

            Divider().overlay(Color.white.opacity(0.10))

            // Quick emoji reactions + message composer
            VStack(spacing: 8) {
                HStack(spacing: 0) {
                    ForEach(partyReactions(), id: \.self) { emoji in
                        Button {
                            model.watchParty.sendReaction(emoji)
                            hapticCount += 1
                        } label: {
                            Text(emoji)
                                .font(.polar(18))
                                .frame(maxWidth: .infinity, minHeight: 40)
                                .background(Color.white.opacity(0.06), in: Circle())
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("React \(emoji)")
                    }
                }

                HStack(spacing: 8) {
                    TextField("Message party…", text: $draft)
                        .font(.polar(14))
                        .foregroundStyle(.white)
                        .focused($composerFocused)
                        .submitLabel(.send)
                        .onSubmit(send)
                        .padding(.horizontal, 13)
                        .frame(height: 40)
                        .background(Color.white.opacity(0.08), in: Capsule())
                        .overlay(Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.75))

                    let canSend = !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    Button(action: send) {
                        Image(systemName: "arrow.up.circle.fill")
                            .font(.system(size: 28))
                            .foregroundStyle(canSend ? .white : .white.opacity(0.28))
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(!canSend)
                    .accessibilityLabel("Send message")
                }
            }
            .padding(.horizontal, 14)
            .padding(.top, 8)
            .padding(.bottom, 10)
        }
    }

    private func participantsStrip(_ party: PartySnapshot) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    Button {
                        UIPasteboard.general.string = party.code
                        copiedCode = true
                        hapticCount += 1
                        Task { @MainActor in
                            try? await Task.sleep(for: .seconds(1.8))
                            copiedCode = false
                        }
                    } label: {
                        HStack(spacing: 5) {
                            Text(copiedCode ? "Copied" : party.code)
                                .font(.system(size: 12, weight: .semibold, design: .monospaced))
                                .lineLimit(1)
                            Image(systemName: copiedCode ? "checkmark" : "doc.on.doc")
                                .font(.system(size: 10, weight: .semibold))
                        }
                        .fixedSize()
                        .foregroundStyle(.white.opacity(0.90))
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(Color.white.opacity(0.11), in: Capsule())
                        .overlay(Capsule().strokeBorder(Color.white.opacity(0.18), lineWidth: 0.5))
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Copy party code \(party.code)")

                    ForEach(party.members, id: \.id) { member in
                        HStack(spacing: 6) {
                            ProfileAvatarView(avatarID: member.avatar, name: member.name, size: 22)
                            Text(member.isMe ? "You" : member.name)
                                .font(.polar(12.5, weight: .semibold))
                                .foregroundStyle(.white.opacity(0.92))
                                .lineLimit(1)
                            if member.isHost {
                                Image(systemName: "crown.fill")
                                    .font(.system(size: 9))
                                    .foregroundStyle(.white.opacity(0.62))
                            }
                            if let behind = member.behindSeconds, behind > 0 {
                                Text("-\(behind)s")
                                    .font(.polar(11, weight: .bold).monospacedDigit())
                                    .foregroundStyle(.orange)
                            }
                        }
                        .padding(.horizontal, 9)
                        .padding(.vertical, 5)
                        .background(Color.white.opacity(0.07), in: Capsule())
                    }

                    if let me = party.members.first(where: \.isMe), let behind = me.behindSeconds, behind > 0 {
                        Button {
                            model.watchParty.syncNow()
                            hapticCount += 1
                        } label: {
                            Label("Sync", systemImage: "arrow.triangle.2.circlepath")
                                .font(.polar(12, weight: .bold))
                                .foregroundStyle(.black)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 5)
                                .background(Color.white, in: Capsule())
                        }
                        .buttonStyle(.plain)
                    } else if party.isHost {
                        Button {
                            model.watchParty.syncEveryone(position: currentPosition)
                            hapticCount += 1
                        } label: {
                            Label("Sync All", systemImage: "arrow.triangle.2.circlepath")
                                .font(.polar(12, weight: .semibold))
                                .foregroundStyle(.white.opacity(0.88))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 5)
                                .background(Color.white.opacity(0.12), in: Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 14)
            }

            if let pb = party.playback, pb.held {
                Label("Waiting for everyone to load…", systemImage: "hourglass")
                    .font(.polar(12, weight: .semibold))
                    .foregroundStyle(.white.opacity(0.75))
                    .padding(.horizontal, 14)
            }
        }
        .padding(.bottom, 10)
    }

    private func send() {
        let trimmed = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        model.watchParty.sendChat(trimmed)
        draft = ""
        hapticCount += 1
    }

    private func dismissKeyboard() {
        composerFocused = false
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }
}
