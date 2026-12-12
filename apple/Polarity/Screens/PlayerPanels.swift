import PolarKit
import SwiftUI

// MARK: - Player Panel Surfaces

private enum PlayerPanelPalette {
    /// Clean dark cinema frost tint matching `PlayerTracksPanel` and `SourcesOverlayView`.
    static let darkFrostTint = Color.black.opacity(0.78)
    /// Speed bottom sheet gradient stops matching the calm monochrome cinema aesthetic.
    static let speedSheetTop = Color(red: 0.055, green: 0.055, blue: 0.063, opacity: 0.96)
    static let speedSheetBottom = Color(red: 0.024, green: 0.024, blue: 0.031, opacity: 0.98)
    /// Reduce Transparency solid fallback.
    static let solidFallback = Color.black.opacity(0.94)
    /// Reduce Transparency solid fallback for floating sheets / HUDs.
    static let solidSheetFallback = Color(red: 18.0 / 255.0, green: 18.0 / 255.0, blue: 20.0 / 255.0)
    /// Outside tap-to-dismiss video scrim behind right-docked panels.
    static let backdropScrim = Color.black.opacity(0.42)
    /// Speed bottom sheet top corner radius.
    static let speedSheetRadius: CGFloat = 18
}

private struct PlayerPanelSurface: View {
    enum Style {
        case rightPanel
        case speedSheet
    }

    let style: Style
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    var body: some View {
        if reduceTransparency {
            switch style {
            case .rightPanel:
                PlayerPanelPalette.solidFallback
            case .speedSheet:
                PlayerPanelPalette.solidSheetFallback
            }
        } else {
            switch style {
            case .rightPanel:
                ZStack {
                    Rectangle().fill(.ultraThinMaterial)
                    PlayerPanelPalette.darkFrostTint
                }
            case .speedSheet:
                ZStack {
                    Rectangle().fill(.ultraThinMaterial)
                    LinearGradient(
                        colors: [PlayerPanelPalette.speedSheetTop, PlayerPanelPalette.speedSheetBottom],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                }
            }
        }
    }
}

/// The player's "choose something" moments (`src/components/player/OptionsOverlay.tsx`): Speed, Audio &
/// Subtitles, Options and Episodes open over the playing video with clean frosted dark cinema glass that
/// falls back cleanly to solid opaque charcoal under Reduce Transparency.
struct PlayerPanelShell<Content: View>: View {
    let title: String?
    let dockTrailing: Bool
    let onClose: () -> Void
    @ViewBuilder let content: () -> Content

    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @State private var shown = false

    init(
        title: String?,
        dockTrailing: Bool = true,
        onClose: @escaping () -> Void,
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.title = title
        self.dockTrailing = dockTrailing
        self.onClose = onClose
        self.content = content
    }

    var body: some View {
        GeometryReader { geo in
            let isDockedRight = dockTrailing && geo.size.width > geo.size.height

            if isDockedRight {
                let panelWidth = min(max(geo.size.width * 0.54, 380), 520)

                ZStack(alignment: .trailing) {
                    (reduceTransparency ? Color.black.opacity(0.55) : PlayerPanelPalette.backdropScrim)
                        .ignoresSafeArea()
                        .contentShape(Rectangle())
                        .onTapGesture(perform: onClose)

                    ZStack(alignment: .topTrailing) {
                        VStack(spacing: 0) {
                            if let title {
                                HStack(spacing: 12) {
                                    Text(title)
                                        .polarText(.section)
                                        .foregroundStyle(PolarColors.onArtworkInk)
                                        .lineLimit(1)
                                    Spacer(minLength: 8)
                                    closeButton
                                }
                                .padding(.leading, 20)
                                .padding(.trailing, 10)
                                .padding(.top, 10)
                                .padding(.bottom, 8)

                                Rectangle()
                                    .fill(Color.white.opacity(0.14))
                                    .frame(height: 0.75)
                            }

                            content()
                                .frame(maxWidth: .infinity, maxHeight: .infinity)
                        }

                        if title == nil {
                            closeButton
                                .padding(.top, 10)
                                .padding(.trailing, 14)
                        }
                    }
                    .frame(width: panelWidth)
                    .frame(maxHeight: .infinity)
                    .background {
                        PlayerPanelSurface(style: .rightPanel)
                            .ignoresSafeArea(edges: [.vertical, .trailing])
                    }
                    .overlay(alignment: .leading) {
                        Rectangle()
                            .fill(Color.white.opacity(0.14))
                            .frame(width: 0.75)
                            .ignoresSafeArea(edges: .vertical)
                    }
                    .offset(x: shown || reduceMotion ? 0 : 24)
                    .opacity(shown ? 1 : 0)
                }
            } else {
                ZStack(alignment: .topTrailing) {
                    PlayerPanelSurface(style: .rightPanel)
                        .ignoresSafeArea()
                        .contentShape(Rectangle())
                        .onTapGesture(perform: onClose)

                    VStack(spacing: 0) {
                        if let title {
                            Text(title)
                                .font(.polar(22, weight: .bold, relativeTo: .title2))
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

                    closeButton
                        .padding(.top, 10)
                        .padding(.trailing, 14)
                }
            }
        }
        .environment(\.colorScheme, .dark)
        .preferredColorScheme(.dark)
        .onAppear {
            if reduceMotion {
                shown = true
            } else {
                withAnimation(.spring(duration: 0.38, bounce: 0)) { shown = true }
            }
        }
    }

    private var closeButton: some View {
        Button(action: onClose) {
            Image(systemName: "xmark")
                .font(.polar(22, weight: .light, relativeTo: .title3))
                .foregroundStyle(.white)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(L10n.Common.close)
    }
}

// MARK: - Speed

/// Playback speed (0.25x–3x): a calm monochrome bottom sheet rising over the foot of the picture with a
/// crisp white-filled track, white capsule knob, and monospaced speed labels.
struct PlayerSpeedSheet: View {
    @Bindable var controller: PolarPlayerController
    let onClose: () -> Void

    static let speeds: [Double] = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 2.5, 3]

    private var sheetShape: UnevenRoundedRectangle {
        UnevenRoundedRectangle(
            topLeadingRadius: PlayerPanelPalette.speedSheetRadius,
            topTrailingRadius: PlayerPanelPalette.speedSheetRadius,
            style: .continuous
        )
    }

    var body: some View {
        GeometryReader { geo in
            let wide = geo.size.width > 600
            let trackWidth = wide ? min(geo.size.width * 0.72, 680) : max(240, geo.size.width - 72)
            let maxSheetHeight = max(136, min(176, geo.size.height * 0.48))
            let minSheetHeight = min(158, maxSheetHeight)
            VStack(spacing: 0) {
                Spacer(minLength: 0)
                ZStack(alignment: .top) {
                    PlayerPanelSurface(style: .speedSheet)
                        .clipShape(sheetShape)
                        .overlay(
                            sheetShape
                                .strokeBorder(Color.white.opacity(0.10), lineWidth: 0.75)
                        )
                        .ignoresSafeArea(edges: [.bottom, .horizontal])

                    VStack(spacing: 4) {
                        HStack(spacing: 10) {
                            Text(L10n.Player.speed)
                                .font(.polar(14, weight: .semibold, relativeTo: .subheadline))
                                .foregroundStyle(.white.opacity(0.7))
                            Spacer()
                            if abs(controller.speed - 1.0) > 0.01 {
                                Button {
                                    controller.setSpeed(1.0)
                                } label: {
                                    Text(PolarL10n.string("apple_player.resetSpeed1x", defaultValue: "Reset 1x"))
                                        .font(.polar(13, weight: .semibold, relativeTo: .caption).monospacedDigit())
                                        .foregroundStyle(.white)
                                        .padding(.horizontal, 12)
                                        .frame(height: 32)
                                        .background(Color.white.opacity(0.14), in: Capsule())
                                        .overlay(Capsule().strokeBorder(Color.white.opacity(0.18), lineWidth: 0.75))
                                        .frame(minWidth: 44, minHeight: 44)
                                        .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel(
                                    PolarL10n.string("apple_player.a11yResetSpeed1x", defaultValue: "Reset playback speed to 1x")
                                )
                            }
                            Button(action: onClose) {
                                Image(systemName: "xmark")
                                    .font(.polar(18, weight: .medium, relativeTo: .body))
                                    .foregroundStyle(.white)
                                    .frame(width: 44, height: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(PolarL10n.string("apple_player.a11yCloseSpeed", defaultValue: "Close playback speed"))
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
                .frame(minHeight: minSheetHeight, maxHeight: maxSheetHeight)
            }
        }
        .environment(\.colorScheme, .dark)
        .preferredColorScheme(.dark)
    }
}

/// The speed track itself (the knob rides the white fill's end; monospaced labels sit under each stop).
struct SpeedTrack: View {
    let speeds: [Double]
    let value: Double
    var compact: Bool = false
    let onChange: (Double) -> Void

    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @GestureState private var isGestureActive = false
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
                // Track and white fill.
                Capsule().fill(Color.white.opacity(0.28))
                    .frame(width: run, height: 4)
                    .position(x: inset + run / 2, y: 16)
                Capsule().fill(PolarColors.progress)
                    .frame(width: max(0, x(index) - inset), height: 4)
                    .position(x: inset + (x(index) - inset) / 2, y: 16)

                // Stop dots
                ForEach(Array(speeds.enumerated()), id: \.offset) { i, _ in
                    Circle()
                        .fill(i <= index ? PolarColors.progress : Color.white.opacity(0.45))
                        .frame(width: 6, height: 6)
                        .position(x: x(i), y: 16)
                }

                // Knob.
                Capsule().fill(PolarColors.progress)
                    .frame(width: dragging ? 38 : 34, height: dragging ? 28 : 24)
                    .shadow(color: Color.black.opacity(0.28), radius: 3, y: 1)
                    .position(x: x(index), y: 16)

                // Labels.
                ForEach(Array(speeds.enumerated()), id: \.offset) { i, s in
                    let isSelected = i == index
                    let showLabel = !compact || isSelected || s == 0.25 || s == 0.5 || s == 1 || s == 1.5 || s == 2 || s == 3
                    if showLabel {
                        VStack(spacing: 4) {
                            Text(formatSpeed(s))
                                .font(
                                    .polar(
                                        compact ? (isSelected ? 14 : 11.5) : (isSelected ? 16 : 14),
                                        weight: isSelected ? .bold : .regular,
                                        relativeTo: .subheadline
                                    )
                                    .monospacedDigit()
                                )
                                .foregroundStyle(isSelected ? .white : .white.opacity(0.55))
                            if s == 1 {
                                Text(PolarL10n.string("apple_player.speedNormal", defaultValue: "Normal"))
                                    .font(.polar(compact ? 11 : 13, weight: .regular, relativeTo: .caption))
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
                    .updating($isGestureActive) { _, state, _ in
                        state = true
                    }
                    .onChanged { g in
                        dragging = true
                        let p = min(1, max(0, (g.location.x - inset) / run))
                        let i = Int((p * CGFloat(last)).rounded())
                        if abs(speeds[i] - value) > 0.001 { onChange(speeds[i]) }
                    }
                    .onEnded { _ in dragging = false }
            )
            .onChange(of: isGestureActive) { _, active in
                if !active && dragging {
                    dragging = false
                }
            }
            .onChange(of: scenePhase) { _, phase in
                if phase != .active && dragging {
                    dragging = false
                }
            }
            .animation(reduceMotion ? nil : .spring(duration: 0.28, bounce: 0.05), value: index)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: dragging)
        }
        .environment(\.layoutDirection, .leftToRight)
        .frame(height: 90)
        .sensoryFeedback(.selection, trigger: index)
        .accessibilityElement()
        .accessibilityLabel(L10n.Player.speed)
        .accessibilityValue(
            value == 1
                ? PolarL10n.string("apple_player.speedNormal", defaultValue: "Normal")
                : formatSpeed(value)
        )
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

/// Audio and Subtitles in Polarity's clean monochrome cinema layout: the picture frosted dark behind,
/// two columns under bold headings, a crisp white check beside what's on, preferred languages above the
/// rule, portrait tabs over one list, and Subtitle Style & Sync controls.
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
    private var onlineSubtitleURLs: Set<String> { Set(controller.externalSubtitles.map(\.url)) }
    private var subtitleTracks: [PlaybackTrack] {
        let online = onlineSubtitleURLs
        return controller.tracks.filter { track in
            guard track.kind == "sub" else { return false }
            // Avoid duplicating online add-on subtitles in both embedded tracks and "Online Subtitles".
            if track.isExternal, let ext = track.externalFilename, online.contains(ext) {
                return false
            }
            return true
        }
    }

    /// The active interface language, device language, and English: what goes above the rule.
    private var preferred: Set<String> {
        var out: Set<String> = ["en"]
        if let lang = PolarL10n.shared.locale.language.languageCode?.identifier { out.insert(lang) }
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
                PlayerPanelSurface(style: .rightPanel)
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture(perform: onClose)

                Group {
                    if wide {
                        HStack(alignment: .top, spacing: geo.size.width * 0.04) {
                            column(heading: L10n.Player.audio, active: true) { audioRows }
                            column(
                                heading: styling
                                    ? PolarL10n.string("apple_player.subtitleStyle", defaultValue: "Subtitle Style")
                                    : L10n.Player.subtitles,
                                active: true
                            ) { subtitleRows }
                        }
                        .padding(.leading, max(28, geo.size.width * 0.08))
                        .padding(.trailing, 76)
                    } else {
                        VStack(alignment: .leading, spacing: 18) {
                            HStack(spacing: 26) {
                                tabHeading(L10n.Player.audio, index: 0)
                                tabHeading(L10n.Player.subtitles, index: 1)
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
                        .font(.polar(22, weight: .light, relativeTo: .title3))
                        .foregroundStyle(.white)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.top, 10)
                .padding(.trailing, 14)
                .accessibilityLabel(L10n.Common.close)
            }
        }
        .environment(\.colorScheme, .dark)
        .preferredColorScheme(.dark)
        .onAppear {
            if reduceMotion {
                shown = true
            } else {
                withAnimation(.spring(duration: 0.4, bounce: 0)) { shown = true }
            }
        }
        .onDisappear {
            model.flushPendingSettingsWrite()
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
                .font(.polar(24, weight: .bold, relativeTo: .title2))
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
                .font(.polar(24, weight: .bold, relativeTo: .title2))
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
        .polarImmediateScrollTouches()
        .overlay(alignment: .bottom) {
            LinearGradient(
                colors: [.clear, Color.black.opacity(0.84)],
                startPoint: .top,
                endPoint: .bottom
            )
            .frame(height: 44)
            .allowsHitTesting(false)
        }
    }

    @ViewBuilder
    private var audioRows: some View {
        if audioTracks.isEmpty {
            TrackRow(label: L10n.Common.default, selected: true) {}
        } else {
            let first = audioTracks.filter { $0.selected || isPreferred($0.lang) }
            let rest = audioTracks.filter { !($0.selected || isPreferred($0.lang)) }
            ForEach(first) { t in
                TrackRow(
                    label: t.localizedLabel,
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
                        label: t.localizedLabel,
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
            TrackRow(label: L10n.Player.subtitles, icon: "chevron.backward", selected: false) {
                if reduceMotion {
                    styling = false
                } else {
                    withAnimation(.easeOut(duration: 0.2)) { styling = false }
                }
            }
            TrackDivider()
            SubtitleStyleControls(controller: controller, model: model, isAnime: isAnime)
            TrackDivider()
            TrackRow(label: PolarL10n.string("apple_player.resetToDefault", defaultValue: "Reset to Default"), icon: "arrow.counterclockwise", selected: false) {
                resetSubtitleStyle()
            }
        } else {
            let first = subtitleTracks.filter { $0.selected || isPreferred($0.lang) }
            let rest = subtitleTracks.filter { !($0.selected || isPreferred($0.lang)) }
            let anyOnlineSelected = controller.selectedExternalSubtitleURL.map { url in
                controller.externalSubtitles.contains(where: { $0.url == url })
            } ?? false
            let noneSelected = subtitleTracks.allSatisfy { !$0.selected } && !anyOnlineSelected
            TrackRow(label: L10n.Player.subtitlesOff, selected: noneSelected) {
                controller.selectSubtitleTrack(nil)
            }
            ForEach(first) { t in
                TrackRow(
                    label: t.localizedLabel,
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
                        label: t.localizedLabel,
                        detail: t.detailBadges.isEmpty ? nil : t.detailBadges.joined(separator: " · "),
                        selected: t.selected
                    ) {
                        controller.selectSubtitleTrack(t)
                    }
                }
            }
            if controller.engineKind == .libmpv && (controller.isLoadingExternalSubtitles || !controller.externalSubtitles.isEmpty) {
                TrackDivider()
                Text(PolarL10n.string("apple_player.onlineSubtitles", defaultValue: "Online Subtitles"))
                    .font(.polar(11, weight: .bold, relativeTo: .caption2))
                    .textCase(PolarL10n.isArabicScriptActive ? nil : .uppercase)
                    .tracking(PolarL10n.isArabicScriptActive ? 0 : 0.8)
                    .foregroundStyle(.white.opacity(0.45))
                    .padding(.leading, 40)
                    .padding(.bottom, 6)
                if controller.isLoadingExternalSubtitles {
                    HStack(spacing: 10) {
                        ProgressView()
                            .controlSize(.small)
                            .tint(.white.opacity(0.75))
                        Text(PolarL10n.string("apple_player.searchingOnlineSubtitles", defaultValue: "Searching online subtitles…"))
                            .font(.polar(13, weight: .medium, relativeTo: .footnote))
                            .foregroundStyle(.white.opacity(0.55))
                    }
                    .padding(.leading, 40)
                    .frame(minHeight: 38)
                }
                ForEach(controller.externalSubtitles, id: \.url) { sub in
                    let isSelected = controller.selectedExternalSubtitleURL == sub.url
                    TrackRow(label: languageName(sub.lang), detail: sub.addon, selected: isSelected) {
                        controller.selectExternalSubtitle(sub)
                    }
                }
            }
            TrackDivider()
            let delayDetail: String? = (controller.engineKind == .libmpv && abs(controller.subtitleAppearance.delaySeconds) > 0.01)
                ? PolarL10n.format(
                    "apple_player.subtitleDelayBadge",
                    defaultValue: "Delay %1$@",
                    String(format: "%+.1fs", controller.subtitleAppearance.delaySeconds)
                )
                : nil
            let styleRowLabel = controller.engineKind == .libmpv
                ? PolarL10n.string("apple_player.subtitleStyleAndSync", defaultValue: "Subtitle Style & Sync")
                : PolarL10n.string("apple_player.subtitleStyle", defaultValue: "Subtitle Style")
            TrackRow(
                label: styleRowLabel,
                detail: delayDetail,
                icon: "textformat.size",
                selected: false
            ) {
                if reduceMotion {
                    styling = true
                } else {
                    withAnimation(.easeOut(duration: 0.2)) { styling = true }
                }
            }
        }
    }

    private func languageName(_ code: String) -> String {
        let resolved = PolarL10n.shared.languageDisplayName(for: code)
        return resolved.isEmpty ? code.uppercased() : resolved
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

/// A clean monochrome row in the player's track lists: a crisp white checkmark beside the active track
/// (bold, white), with inactive tracks quieter and zero heavy boxes or colored borders.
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
                        Image(systemName: icon)
                            .font(.polar(17, weight: .regular, relativeTo: .body))
                    } else {
                        Image(systemName: "checkmark")
                            .font(.polar(20, weight: .semibold, relativeTo: .title3))
                            .opacity(selected ? 1 : 0)
                    }
                }
                .frame(width: 26)
                HStack(spacing: 8) {
                    Text(label)
                        .font(.polar(17, weight: selected ? .bold : .regular, relativeTo: .body))
                        .lineLimit(1)
                    if let detail {
                        Text(detail)
                            .font(.polar(13, relativeTo: .footnote).monospacedDigit())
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
        let list = [(platformDefault, L10n.Common.default)]
            + ["OpenDyslexic", "Polarity Sans", "Avenir Next", "Futura", "Georgia", "Times New Roman", "Menlo"].map { ($0, $0) }
        return list.contains { $0.0 == current } ? list : list + [(current, current)]
    }

    static var colors: [(String, String)] {
        [
            ("#FFFFFF", PolarL10n.string("apple_player.colorWhite", defaultValue: "White")),
            ("#FFE45C", PolarL10n.string("apple_player.colorYellow", defaultValue: "Yellow")),
            ("#6BE3FF", PolarL10n.string("apple_player.colorCyan", defaultValue: "Cyan")),
            ("#7CF29A", PolarL10n.string("apple_player.colorGreen", defaultValue: "Green")),
            ("#FF8AD8", PolarL10n.string("apple_player.colorPink", defaultValue: "Pink")),
        ]
    }

    static var outlineColors: [(String, String)] {
        [
            ("#000000", PolarL10n.string("apple_player.colorBlack", defaultValue: "Black")),
            ("#4A4A4A", PolarL10n.string("apple_player.colorGrey", defaultValue: "Grey")),
            ("#FFFFFF", PolarL10n.string("apple_player.colorWhite", defaultValue: "White")),
        ]
    }

    static var outlines: [(String, String)] {
        [
            ("none", L10n.Common.none),
            ("thin", PolarL10n.string("apple_player.outlineThin", defaultValue: "Thin")),
            ("medium", PolarL10n.string("apple_player.outlineMedium", defaultValue: "Medium")),
            ("thick", PolarL10n.string("apple_player.outlineThick", defaultValue: "Thick")),
        ]
    }

    static var backgrounds: [(Int, String)] {
        [
            (0, L10n.Common.none),
            (40, PolarL10n.string("apple_player.backgroundLight", defaultValue: "Light")),
            (75, PolarL10n.string("apple_player.backgroundDark", defaultValue: "Dark")),
        ]
    }

    static let defaults = PolarSettingsDocument()
}

/// Subtitle Style (`PhoneSubtitleStyle.tsx` / `DeskSubtitleStyle.tsx`): live preview, `-30s...30s` delay slider
/// + `Previous Line` / `Next Line` quick step controls, widened `50...200%` size slider, font, position, color,
/// opacity, outline, and background.
private struct SubtitleStyleControls: View {
    @Bindable var controller: PolarPlayerController
    @Bindable var model: AppModel
    let isAnime: Bool

    @Environment(\.motionReduced) private var reduceMotion
    @State private var lineStepHapticCount = 0

    private var style: PolarSettingsDocument { model.settings }

    private var delayBinding: Binding<Double> {
        Binding(
            get: { min(30.0, max(-30.0, controller.subtitleAppearance.delaySeconds)) },
            set: { setDelay($0) }
        )
    }

    private var sizeBinding: Binding<Double> {
        Binding(
            get: { Double(min(200, max(50, style.subtitleSize))) },
            set: { raw in
                let snapped = min(200, max(50, Int((raw / 5.0).rounded()) * 5))
                changeDebounced { $0.subtitleSize = snapped }
            }
        )
    }

    private var delayHint: String {
        let d = controller.subtitleAppearance.delaySeconds
        if abs(d) < 0.05 { return PolarL10n.string("apple_player.subtitleInSync", defaultValue: "In sync") }
        return d > 0
            ? PolarL10n.string("apple_player.subtitleLater", defaultValue: "Subtitles later")
            : PolarL10n.string("apple_player.subtitleEarlier", defaultValue: "Subtitles earlier")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            SubtitlePreview(style: style)
                .padding(.bottom, 10)

            // Delay slider (-30s ... +30s) + fine ±0.1s steppers + line step (libmpv only)
            if controller.engineKind == .libmpv {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 8) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(PolarL10n.string("apple_player.delay", defaultValue: "Delay"))
                            .font(.polar(17, relativeTo: .body))
                            .foregroundStyle(.white.opacity(0.75))
                        Text(delayHint)
                            .font(.polar(12, weight: .medium, relativeTo: .caption))
                            .foregroundStyle(.white.opacity(0.45))
                    }
                    Spacer(minLength: 8)
                    if abs(controller.subtitleAppearance.delaySeconds) > 0.01 {
                        Button(action: resetDelay) {
                            Image(systemName: "arrow.counterclockwise")
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(.white.opacity(0.75))
                                .frame(width: 44, height: 44)
                                .contentShape(Circle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(PolarL10n.string("apple_player.a11yResetSubtitleDelay", defaultValue: "Reset subtitle delay"))
                    }
                    Text(String(format: "%+.1fs", controller.subtitleAppearance.delaySeconds))
                        .font(.polar(16, weight: .bold, relativeTo: .headline).monospacedDigit())
                        .foregroundStyle(.white)
                        .frame(minWidth: 62, alignment: .trailing)
                        .contentTransition(.numericText())
                }

                HStack(spacing: 8) {
                    stepButton(
                        "minus",
                        label: PolarL10n.string("apple_player.a11yDecreaseSubtitleDelay", defaultValue: "Decrease subtitle delay"),
                        action: controller.subtitleAppearance.delaySeconds > -30.0 ? { adjustDelay(-0.1) } : nil
                    )
                    Slider(value: delayBinding, in: -30...30, step: 0.1)
                        .tint(.white)
                        .accessibilityLabel(PolarL10n.string("apple_player.a11ySubtitleDelay", defaultValue: "Subtitle delay"))
                        .accessibilityValue(
                            PolarL10n.format(
                                "apple_player.a11ySecondsOffset",
                                defaultValue: "%1$@ seconds",
                                String(format: "%+.1f", controller.subtitleAppearance.delaySeconds)
                            )
                        )
                    stepButton(
                        "plus",
                        label: PolarL10n.string("apple_player.a11yIncreaseSubtitleDelay", defaultValue: "Increase subtitle delay"),
                        action: controller.subtitleAppearance.delaySeconds < 30.0 ? { adjustDelay(0.1) } : nil
                    )
                }

                // Quick subtitle line step controls (mpv `sub-step` ±1)
                HStack(spacing: 8) {
                    Button {
                        controller.stepSubtitleLine(by: -1)
                        lineStepHapticCount += 1
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: "chevron.backward")
                                .font(.polar(11, weight: .bold, relativeTo: .caption2))
                            Text(PolarL10n.string("apple_player.previousLine", defaultValue: "Previous Line"))
                                .font(.polar(13, weight: .semibold, relativeTo: .caption))
                                .lineLimit(1)
                        }
                        .foregroundStyle(.white.opacity(0.9))
                        .frame(maxWidth: .infinity)
                        .frame(height: 36)
                        .background(Color.white.opacity(0.10), in: Capsule())
                        .overlay(Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.75))
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(PosterPressStyle())
                    .accessibilityLabel(PolarL10n.string("apple_player.previousLine", defaultValue: "Previous Line"))

                    Button {
                        controller.stepSubtitleLine(by: 1)
                        lineStepHapticCount += 1
                    } label: {
                        HStack(spacing: 5) {
                            Text(PolarL10n.string("apple_player.nextLine", defaultValue: "Next Line"))
                                .font(.polar(13, weight: .semibold, relativeTo: .caption))
                                .lineLimit(1)
                            Image(systemName: "chevron.forward")
                                .font(.polar(11, weight: .bold, relativeTo: .caption2))
                        }
                        .foregroundStyle(.white.opacity(0.9))
                        .frame(maxWidth: .infinity)
                        .frame(height: 36)
                        .background(Color.white.opacity(0.10), in: Capsule())
                        .overlay(Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.75))
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(PosterPressStyle())
                    .accessibilityLabel(PolarL10n.string("apple_player.nextLine", defaultValue: "Next Line"))
                }
            }
            .padding(.bottom, 4)
            }

            row(PolarL10n.string("apple_player.subtitleFont", defaultValue: "Font")) {
                Menu {
                    Button {
                        change { $0.subtitleFontFromSubtitles = true }
                    } label: {
                        let fromSubs = PolarL10n.string("apple_player.fontFromSubtitles", defaultValue: "From the Subtitles")
                        if style.subtitleFontFromSubtitles { Label(fromSubs, systemImage: "checkmark") } else { Text(fromSubs) }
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
                        Image(systemName: "chevron.up.chevron.down")
                            .font(.polar(12, weight: .semibold, relativeTo: .caption2))
                    }
                    .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 14)
                    .frame(height: 36)
                    .background(Color.white.opacity(0.12), in: Capsule())
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
            }

            // Size slider (50% ... 200%) + steppers
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Text(PolarL10n.string("apple_player.subtitleSize", defaultValue: "Size"))
                        .font(.polar(17, relativeTo: .body))
                        .foregroundStyle(.white.opacity(0.75))
                    Spacer(minLength: 8)
                    Text("\(style.subtitleSize)%")
                        .font(.polar(16, weight: .bold, relativeTo: .headline).monospacedDigit())
                        .foregroundStyle(.white)
                        .contentTransition(.numericText())
                }
                HStack(spacing: 8) {
                    stepButton(
                        "minus",
                        label: PolarL10n.string("apple_player.a11ySmallerSubtitles", defaultValue: "Smaller subtitles"),
                        action: style.subtitleSize > 50 ? { change { $0.subtitleSize = max(50, $0.subtitleSize - 10) } } : nil
                    )
                    Slider(value: sizeBinding, in: 50...200, step: 5)
                        .tint(.white)
                        .accessibilityLabel(PolarL10n.string("apple_player.a11ySubtitleSize", defaultValue: "Subtitle size"))
                        .accessibilityValue(
                            PolarL10n.format("apple_player.a11yPercent", defaultValue: "%1$lld percent", Int64(style.subtitleSize))
                        )
                    stepButton(
                        "plus",
                        label: PolarL10n.string("apple_player.a11yLargerSubtitles", defaultValue: "Larger subtitles"),
                        action: style.subtitleSize < 200 ? { change { $0.subtitleSize = min(200, $0.subtitleSize + 10) } } : nil
                    )
                }
            }
            .padding(.vertical, 2)

            stepper(
                PolarL10n.string("apple_player.subtitlePosition", defaultValue: "Position"),
                value: style.subtitleRaise == 0
                    ? PolarL10n.string("apple_player.positionBottom", defaultValue: "Bottom")
                    : "+\(style.subtitleRaise)%",
                minus: style.subtitleRaise > 0 ? { change { $0.subtitleRaise = max(0, $0.subtitleRaise - 5) } } : nil,
                plus: style.subtitleRaise < 40 ? { change { $0.subtitleRaise = min(40, $0.subtitleRaise + 5) } } : nil
            )
            row(PolarL10n.string("apple_player.subtitleColor", defaultValue: "Color")) {
                swatches(SubtitleStyleOptions.colors, selected: style.subtitleColor) { hex in change { $0.subtitleColor = hex } }
            }
            stepper(
                PolarL10n.string("apple_player.subtitleOpacity", defaultValue: "Opacity"),
                value: "\(style.subtitleOpacity)%",
                minus: style.subtitleOpacity > 20 ? { change { $0.subtitleOpacity = max(20, $0.subtitleOpacity - 10) } } : nil,
                plus: style.subtitleOpacity < 100 ? { change { $0.subtitleOpacity = min(100, $0.subtitleOpacity + 10) } } : nil
            )
            row(PolarL10n.string("apple_player.subtitleOutline", defaultValue: "Outline")) {
                chips(SubtitleStyleOptions.outlines, selected: style.subtitleOutline) { v in change { $0.subtitleOutline = v } }
            }
            if style.subtitleOutline != "none" {
                row(PolarL10n.string("apple_player.subtitleOutlineColor", defaultValue: "Outline Color")) {
                    swatches(SubtitleStyleOptions.outlineColors, selected: style.subtitleOutlineColor) { hex in change { $0.subtitleOutlineColor = hex } }
                }
                .transition(.opacity)
            }
            row(PolarL10n.string("apple_player.subtitleBackground", defaultValue: "Background")) {
                chips(SubtitleStyleOptions.backgrounds, selected: style.subtitleBackground) { v in change { $0.subtitleBackground = v } }
            }
        }
        .sensoryFeedback(.selection, trigger: lineStepHapticCount)
        .animation(reduceMotion ? nil : .spring(duration: 0.3, bounce: 0), value: style.subtitleOutline)
    }

    private var fontLabel: String {
        if style.subtitleFontFromSubtitles {
            return PolarL10n.string("apple_player.fontFromSubtitles", defaultValue: "From the Subtitles")
        }
        return SubtitleStyleOptions.fonts(current: style.subtitleFont).first { $0.0 == style.subtitleFont }?.1 ?? style.subtitleFont
    }

    /// Saves a change immediately for discrete taps and restyles live playback.
    private func change(_ edit: (inout PolarSettingsDocument) -> Void) {
        var next = model.settings
        edit(&next)
        guard next != model.settings else { return }
        model.saveSettings(next)
        controller.applySubtitleStyle(from: next.playerPreferences(isAnime: isAnime))
    }

    /// Applies live subtitle restyling at 60fps during slider drags while debouncing disk persistence.
    private func changeDebounced(_ edit: (inout PolarSettingsDocument) -> Void) {
        var next = model.settings
        edit(&next)
        guard next != model.settings else { return }
        model.saveSettingsDebounced(next)
        controller.applySubtitleStyle(from: next.playerPreferences(isAnime: isAnime))
    }

    private func setDelay(_ seconds: Double) {
        var next = controller.subtitleAppearance
        let clamped = min(30.0, max(-30.0, (seconds * 10.0).rounded() / 10.0))
        next.delaySeconds = abs(clamped) < 0.05 ? 0 : clamped
        controller.applySubtitleAppearance(next)
    }

    private func adjustDelay(_ by: Double) {
        setDelay(controller.subtitleAppearance.delaySeconds + by)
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
            .font(.polar(17, relativeTo: .body))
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
                            .font(.polar(12, weight: .semibold, relativeTo: .caption))
                            .foregroundStyle(.white.opacity(0.75))
                            .frame(width: 44, height: 44)
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(PolarL10n.format("apple_player.a11yResetSetting", defaultValue: "Reset %1$@", label))
                }
                stepButton(
                    "minus",
                    label: PolarL10n.format("apple_player.a11yDecreaseSetting", defaultValue: "Less %1$@", label),
                    action: minus
                )
                Text(value)
                    .font(.polar(16, weight: .bold, relativeTo: .headline).monospacedDigit())
                    .foregroundStyle(.white)
                    .frame(minWidth: 64)
                    .contentTransition(.numericText())
                    .animation(reduceMotion ? nil : .snappy(duration: 0.2), value: value)
                stepButton(
                    "plus",
                    label: PolarL10n.format("apple_player.a11yIncreaseSetting", defaultValue: "More %1$@", label),
                    action: plus
                )
            }
        }
        .accessibilityElement(children: .contain)
    }

    private func stepButton(_ icon: String, label: String, action: (() -> Void)?) -> some View {
        Button { action?() } label: {
            Image(systemName: icon)
                .font(.polar(13, weight: .semibold, relativeTo: .caption))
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
                        .font(.polar(14, weight: .semibold, relativeTo: .subheadline))
                        .foregroundStyle(on ? PolarColors.onArtworkPillInk : .white.opacity(0.85))
                        .padding(.horizontal, 11)
                        .frame(height: 32)
                        .background(on ? PolarColors.onArtworkPillLight : Color.white.opacity(0.12), in: Capsule())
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

/// A line drawn as subtitles will be: their font (including crisp OpenDyslexic), size (`50...200%`),
/// colour, opacity, outline, and background box.
private struct SubtitlePreview: View {
    let style: PolarSettingsDocument

    @Environment(\.motionReduced) private var reduceMotion

    private var isOpenDyslexic: Bool {
        !style.subtitleFontFromSubtitles && style.subtitleFont == "OpenDyslexic"
    }

    private var activeFontBadge: String? {
        if style.subtitleFontFromSubtitles { return nil }
        if isOpenDyslexic { return "OpenDyslexic" }
        if PlayerPreferences.platformDefaultFonts.contains(style.subtitleFont) { return nil }
        return style.subtitleFont
    }

    var body: some View {
        let clampedPct = Double(min(200, max(50, style.subtitleSize)))
        // Scale smoothly across 50...200% while preventing vertical overflow in the preview box.
        let size = min(28, max(10, 15.5 * clampedPct / 100.0))
        let outline: CGFloat = ["thin": 0.9, "medium": 1.4, "thick": 2.0][style.subtitleOutline] ?? 0
        let diagonal = outline * 0.72
        let ink = Color(polarHex: style.subtitleOutlineColor)
        let maxLift: CGFloat = 34
        let liftOffset = min(maxLift, CGFloat(min(40, max(0, style.subtitleRaise))) * 0.85)

        ZStack {
            LinearGradient(
                colors: [Color(white: 0.08), Color(white: 0.03)],
                startPoint: .top,
                endPoint: .bottom
            )

            Text(
                isOpenDyslexic
                    ? PolarL10n.string("apple_player.subtitlePreviewReadable", defaultValue: "Readable subtitles look like this.")
                    : PolarL10n.string("apple_player.subtitlePreviewSample", defaultValue: "Subtitles will look like this.")
            )
                .font(font(size: size))
                .tracking((isOpenDyslexic && !PolarL10n.isArabicScriptActive) ? 0.35 : 0)
                .lineSpacing(isOpenDyslexic ? 2.5 : 1)
                .foregroundStyle(Color(polarHex: style.subtitleColor).opacity(Double(style.subtitleOpacity) / 100))
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: outline, y: 0)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: -outline, y: 0)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: 0, y: outline)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: 0, y: -outline)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: diagonal, y: diagonal)
                .shadow(color: outline > 0 ? ink : .clear, radius: 0, x: -diagonal, y: -diagonal)
                .shadow(color: Color.black.opacity(outline > 0 || style.subtitleBackground > 0 ? 0.65 : 0.25), radius: 1.2, y: 1)
                .padding(.horizontal, style.subtitleBackground > 0 ? 9 : 2)
                .padding(.vertical, style.subtitleBackground > 0 ? 4 : 1)
                .background(Color.black.opacity(Double(style.subtitleBackground) / 100), in: RoundedRectangle(cornerRadius: 4, style: .continuous))
                .multilineTextAlignment(.center)
                .lineLimit(2)
                .minimumScaleFactor(0.72)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                .padding(.bottom, 12 + liftOffset)
                .padding(.horizontal, 12)
        }
        .overlay(alignment: .topTrailing) {
            if let badge = activeFontBadge {
                Text(badge)
                    .polarText(.micro)
                    .foregroundStyle(.white.opacity(0.75))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Color.white.opacity(0.10), in: Capsule())
                    .padding(8)
            }
        }
        .frame(height: 120)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(Color.white.opacity(0.12), lineWidth: 0.75))
        .animation(reduceMotion ? nil : .spring(duration: 0.28, bounce: 0), value: style)
        .accessibilityHidden(true)
    }

    private func font(size: Double) -> Font {
        if style.subtitleFontFromSubtitles || PlayerPreferences.platformDefaultFonts.contains(style.subtitleFont) {
            return .custom("Helvetica Neue", size: size).weight(.semibold)
        }
        if style.subtitleFont == "OpenDyslexic" {
            return .openDyslexic(size, bold: false)
        }
        if style.subtitleFont == "Polarity Sans" {
            return .polar(size, weight: .semibold)
        }
        return .custom(style.subtitleFont, size: size)
    }
}

// MARK: - Options

/// Sound, picture, sleep timer, stats-for-nerds, and switching to another source — styled in the same
/// clean cardless monochrome cinema language as `PlayerTracksPanel` and `SourcesOverlayView`.
struct PlayerOptionsPanel: View {
    @Bindable var controller: PolarPlayerController
    @Binding var showStats: Bool
    let isSeries: Bool?
    let onSwitchSource: () -> Void
    let onClose: () -> Void

    @Environment(\.motionReduced) private var reduceMotion

    init(
        controller: PolarPlayerController,
        showStats: Binding<Bool>,
        isSeries: Bool? = nil,
        onSwitchSource: @escaping () -> Void,
        onClose: @escaping () -> Void
    ) {
        self._controller = Bindable(wrappedValue: controller)
        self._showStats = showStats
        self.isSeries = isSeries
        self.onSwitchSource = onSwitchSource
        self.onClose = onClose
    }

    private var resolvedIsSeries: Bool {
        if let isSeries { return isSeries }
        guard let req = controller.activeRequest else { return false }
        if !req.episodes.isEmpty || req.season != nil || req.episode != nil {
            return true
        }
        return req.card.kind.lowercased() == "series"
    }

    var body: some View {
        PlayerPanelShell(title: nil, dockTrailing: false, onClose: onClose) {
            GeometryReader { geo in
                let wide = geo.size.width > 640
                ScrollView(showsIndicators: false) {
                    Group {
                        if wide {
                            HStack(alignment: .top, spacing: max(32, geo.size.width * 0.045)) {
                                VStack(alignment: .leading, spacing: 28) {
                                    if controller.engineKind == .libmpv {
                                        soundSection
                                    }
                                    toolsSection
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)

                                VStack(alignment: .leading, spacing: 28) {
                                    pictureSection
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                        } else {
                            VStack(alignment: .leading, spacing: 28) {
                                if controller.engineKind == .libmpv {
                                    soundSection
                                }
                                pictureSection
                                toolsSection
                            }
                        }
                    }
                    .frame(maxWidth: 880)
                    .padding(.leading, wide ? max(28, geo.size.width * 0.06) : 24)
                    .padding(.trailing, wide ? 76 : 24)
                    .padding(.top, 24)
                    .padding(.bottom, max(44, geo.safeAreaInsets.bottom + 32))
                    .frame(maxWidth: .infinity)
                }
                .polarImmediateScrollTouches()
                .overlay(alignment: .bottom) {
                    LinearGradient(
                        colors: [.clear, Color.black.opacity(0.84)],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                    .frame(height: 48)
                    .allowsHitTesting(false)
                }
                .frame(width: geo.size.width, height: geo.size.height)
            }
        }
    }

    private var soundSection: some View {
        section(PolarL10n.string("apple_player.sectionSound", defaultValue: "Sound")) {
            toggleRow(
                PolarL10n.string("apple_player.dialogueBoost", defaultValue: "Dialogue Boost"),
                detail: PolarL10n.string("apple_player.dialogueBoostDetail", defaultValue: "Lifts voices over music and effects"),
                on: tune(\.dialogueBoost)
            )
            optionHairline
            toggleRow(
                PolarL10n.string("apple_player.volumeLeveling", defaultValue: "Volume Leveling"),
                detail: PolarL10n.string("apple_player.volumeLevelingDetail", defaultValue: "Evens out loud and quiet scenes"),
                on: tune(\.volumeLeveling)
            )
            optionHairline
            choiceRow(
                PolarL10n.string("apple_player.dynamicRange", defaultValue: "Dynamic Range"),
                options: [
                    (PolarL10n.string("apple_player.drcPure", defaultValue: "Pure"), PlayerDrcProfile.pure),
                    (PolarL10n.string("apple_player.drcLivingRoom", defaultValue: "Living Room"), .livingRoom),
                    (PolarL10n.string("apple_player.drcLateNight", defaultValue: "Late Night"), .lateNight),
                ],
                value: tune(\.drcProfile)
            )
            if controller.engineKind == .libmpv {
                optionHairline
                audioDelayRow
            }
        }
    }

    private var pictureSection: some View {
        section(PolarL10n.string("apple_player.sectionPicture", defaultValue: "Picture")) {
            aspectRatioRow
            if controller.engineKind == .libmpv {
                optionHairline
                toggleRow(
                    PolarL10n.string("apple_player.deinterlace", defaultValue: "Deinterlace"),
                    detail: PolarL10n.string("apple_player.deinterlaceDetail", defaultValue: "Smooths interlaced broadcast video"),
                    on: tune(\.deinterlace)
                )
                optionHairline
                choiceRow(
                    PolarL10n.string("apple_player.hdrOutput", defaultValue: "HDR Output"),
                    options: [
                        (PolarL10n.string("apple_player.auto", defaultValue: "Auto"), VideoHdrMode.auto),
                        ("HDR", .hdr),
                        ("SDR", .sdr),
                    ],
                    value: tune(\.hdrMode)
                )
                optionHairline
                choiceRow(
                    PolarL10n.string("apple_player.deband", defaultValue: "Deband"),
                    options: [
                        (L10n.Common.off, PlayerDebandMode.off),
                        (PolarL10n.string("apple_player.auto", defaultValue: "Auto"), .auto),
                        (L10n.Common.on, .on),
                    ],
                    value: tune(\.deband)
                )
                optionHairline
                toggleRow(
                    PolarL10n.string("apple_player.hardwareDecoding", defaultValue: "Hardware Decoding"),
                    detail: PolarL10n.string("apple_player.hardwareDecodingDetail", defaultValue: "VideoToolbox GPU acceleration"),
                    on: tune(\.hwdec)
                )
                optionHairline
                choiceRow(
                    PolarL10n.string("apple_player.readAheadBuffer", defaultValue: "Read-Ahead Buffer"),
                    options: PlayerBufferPreset.allCases.map { ($0.label, $0) },
                    value: tune(\.bufferPreset)
                )
            }
        }
    }

    private var toolsSection: some View {
        section(PolarL10n.string("apple_player.sectionPlaybackTools", defaultValue: "Playback & Tools")) {
            sleepTimerRow
            optionHairline
            toggleRow(
                PolarL10n.string("apple_player.statsForNerds", defaultValue: "Stats for Nerds"),
                detail: PolarL10n.string("apple_player.statsForNerdsDetail", defaultValue: "Live codec, FPS, cache & sync telemetry"),
                on: $showStats
            )
            optionHairline
            Button(action: onSwitchSource) {
                HStack(spacing: 12) {
                    Image(systemName: "square.stack.3d.up")
                        .font(.polar(16, weight: .medium, relativeTo: .body))
                        .foregroundStyle(.white.opacity(0.85))
                    Text(PolarL10n.string("apple_player.switchSource", defaultValue: "Switch Source"))
                        .font(.polar(16, weight: .medium, relativeTo: .body))
                        .foregroundStyle(.white)
                    Spacer()
                    Image(systemName: "chevron.forward")
                        .font(.polar(12, weight: .bold, relativeTo: .caption))
                        .foregroundStyle(.white.opacity(0.45))
                }
                .frame(minHeight: 50)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
    }

    private var optionHairline: some View {
        Rectangle()
            .fill(Color.white.opacity(0.12))
            .frame(height: 0.75)
    }

    private var aspectRatioRow: some View {
        let effectiveAspectMode: VideoAspectMode = {
            guard controller.engineKind == .avPlayer else { return controller.tune.aspectMode }
            switch controller.tune.aspectMode {
            case .fill, .stretch: return controller.tune.aspectMode
            default: return .fit
            }
        }()
        return VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(PolarL10n.string("apple_player.aspectAndZoom", defaultValue: "Aspect & Zoom"))
                    .font(.polar(16, weight: .medium, relativeTo: .body))
                    .foregroundStyle(.white)
                Spacer()
                Text(effectiveAspectMode.label)
                    .font(.polar(13, weight: .semibold, relativeTo: .caption).monospacedDigit())
                    .foregroundStyle(.white.opacity(effectiveAspectMode == .auto ? 0.50 : 0.85))
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    let modes: [VideoAspectMode] = controller.engineKind == .libmpv
                        ? VideoAspectMode.allCases
                        : [.fit, .fill, .stretch]
                    ForEach(modes) { mode in
                        let selected = effectiveAspectMode == mode
                        Button {
                            var next = controller.tune
                            next.aspectMode = mode
                            next.zoomFill = (mode == .fill)
                            controller.applyTune(next)
                        } label: {
                            Text(mode.label)
                                .font(.polar(13.5, weight: .semibold, relativeTo: .subheadline).monospacedDigit())
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                                .foregroundStyle(selected ? PolarColors.onArtworkPillInk : .white.opacity(0.84))
                                .padding(.horizontal, 14)
                                .frame(height: 34)
                                .background(
                                    selected ? PolarColors.onArtworkPillLight : Color.white.opacity(0.11),
                                    in: Capsule()
                                )
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
                .padding(.trailing, 4)
            }
            .polarImmediateScrollTouches()
        }
        .padding(.vertical, 8)
    }

    private var audioDelayRow: some View {
        let hasAudioDelay = abs(controller.tune.audioDelaySeconds) > 0.005
        return HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(PolarL10n.string("apple_player.audioSync", defaultValue: "Audio Sync"))
                    .font(.polar(16, weight: .medium, relativeTo: .body))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Text(PolarL10n.string("apple_player.audioSyncDetail", defaultValue: "Shift audio timing"))
                    .font(.polar(12.5, relativeTo: .caption))
                    .foregroundStyle(.white.opacity(0.50))
                    .lineLimit(1)
            }
            Spacer(minLength: 4)
            HStack(spacing: 2) {
                if hasAudioDelay {
                    Button {
                        var next = controller.tune
                        next.audioDelaySeconds = 0
                        controller.applyTune(next)
                    } label: {
                        Image(systemName: "arrow.counterclockwise")
                            .font(.polar(12, weight: .semibold, relativeTo: .caption))
                            .foregroundStyle(.white.opacity(0.75))
                            .frame(width: 44, height: 44)
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(PolarL10n.string("apple_player.a11yResetAudioSync", defaultValue: "Reset audio sync"))
                }
                Button {
                    adjustAudioDelay(-0.05)
                } label: {
                    Image(systemName: "minus")
                        .font(.polar(13, weight: .semibold, relativeTo: .caption))
                        .foregroundStyle(.white)
                        .frame(width: 30, height: 30)
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.38), lineWidth: 1.1))
                        .frame(width: 44, height: 44)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(PolarL10n.string("apple_player.a11yDecreaseAudioDelay", defaultValue: "Decrease audio delay"))

                Text(String(format: "%+.2fs", controller.tune.audioDelaySeconds))
                    .font(.polar(14.5, weight: .bold, relativeTo: .subheadline).monospacedDigit())
                    .foregroundStyle(hasAudioDelay ? .white : .white.opacity(0.82))
                    .fixedSize()
                    .frame(minWidth: 56)

                Button {
                    adjustAudioDelay(0.05)
                } label: {
                    Image(systemName: "plus")
                        .font(.polar(13, weight: .semibold, relativeTo: .caption))
                        .foregroundStyle(.white)
                        .frame(width: 30, height: 30)
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.38), lineWidth: 1.1))
                        .frame(width: 44, height: 44)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(PolarL10n.string("apple_player.a11yIncreaseAudioDelay", defaultValue: "Increase audio delay"))
            }
            .layoutPriority(1)
        }
        .frame(minHeight: 54)
        .padding(.vertical, 2)
    }

    private var sleepTimerRow: some View {
        let isSeriesTitle = resolvedIsSeries
        return VStack(alignment: .leading, spacing: 6) {
            HStack {
                Label(PolarL10n.string("apple_player.sleepTimer", defaultValue: "Sleep Timer"), systemImage: "moon.zzz")
                    .font(.polar(16, weight: .medium, relativeTo: .body))
                    .foregroundStyle(.white)
                Spacer()
                if controller.sleepTimerChoice != .off {
                    if let rem = controller.sleepTimerRemainingSeconds {
                        Text(PlaybackTimeFormat.clock(Double(rem)))
                            .font(.polar(13, weight: .semibold, relativeTo: .caption).monospacedDigit())
                            .foregroundStyle(.white.opacity(0.85))
                    } else if controller.sleepTimerChoice == .endOfEpisode {
                        Text(controller.sleepTimerChoice.label(isSeries: isSeriesTitle))
                            .font(.polar(13, weight: .semibold, relativeTo: .caption))
                            .foregroundStyle(.white.opacity(0.85))
                    }
                }
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(SleepTimerChoice.allCases) { choice in
                        let selected = controller.sleepTimerChoice == choice
                        let labelText = choice.label(isSeries: isSeriesTitle)
                        Button {
                            controller.setSleepTimer(choice)
                        } label: {
                            Text(labelText)
                                .font(.polar(13, weight: .semibold, relativeTo: .subheadline).monospacedDigit())
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                                .foregroundStyle(selected ? PolarColors.onArtworkPillInk : .white.opacity(0.84))
                                .padding(.horizontal, 13)
                                .frame(height: 34)
                                .background(
                                    selected ? PolarColors.onArtworkPillLight : Color.white.opacity(0.11),
                                    in: Capsule()
                                )
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
                .padding(.trailing, 4)
            }
            .polarImmediateScrollTouches()
        }
        .padding(.vertical, 8)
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
        VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .font(.polar(22, weight: .bold, relativeTo: .title2))
                .tracking(-0.3)
                .foregroundStyle(.white)
                .padding(.bottom, 10)
            rows()
        }
    }

    private func toggleRow(_ label: String, detail: String, on: Binding<Bool>) -> some View {
        Toggle(isOn: on) {
            VStack(alignment: .leading, spacing: 2) {
                Text(label)
                    .font(.polar(16, weight: .medium, relativeTo: .body))
                    .foregroundStyle(.white)
                Text(detail)
                    .font(.polar(12.5, relativeTo: .caption))
                    .foregroundStyle(.white.opacity(0.50))
            }
        }
        .tint(PolarColors.online)
        .padding(.vertical, 8)
        .frame(minHeight: 54)
    }

    private func choiceRow<T: Hashable>(_ label: String, options: [(String, T)], value: Binding<T>) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(label)
                .font(.polar(16, weight: .medium, relativeTo: .body))
                .foregroundStyle(.white)
            HStack(spacing: 4) {
                ForEach(options, id: \.1) { name, option in
                    let selected = value.wrappedValue == option
                    Button {
                        if reduceMotion {
                            value.wrappedValue = option
                        } else {
                            withAnimation(.easeOut(duration: 0.16)) {
                                value.wrappedValue = option
                            }
                        }
                    } label: {
                        Text(name)
                            .font(.polar(13.5, weight: selected ? .bold : .semibold, relativeTo: .subheadline))
                            .lineLimit(1)
                            .minimumScaleFactor(0.82)
                            .foregroundStyle(selected ? PolarColors.onArtworkPillInk : .white.opacity(0.78))
                            .frame(maxWidth: .infinity)
                            .frame(height: 36)
                            .background(
                                selected ? PolarColors.onArtworkPillLight : .clear,
                                in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                            )
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(selected ? .isSelected : [])
                }
            }
            .padding(.horizontal, 4)
            .background(
                Color.white.opacity(0.08),
                in: RoundedRectangle(cornerRadius: 11, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 11, style: .continuous)
                    .strokeBorder(Color.white.opacity(0.12), lineWidth: 0.5)
            )
        }
        .padding(.vertical, 10)
    }
}

// MARK: - Stats for Nerds HUD

/// Compact live technical telemetry overlay. When initialized with a `PolarPlayerController`, refreshes
/// asynchronously off `@MainActor` via `await controller.collectStatsAsync()`; also remains fully
/// backward-compatible with pre-fetched `stats:` snapshots.
struct PlayerStatsHudView: View {
    private let initialStats: PlayerStatsSnapshot?
    private let controller: PolarPlayerController?
    let onClose: () -> Void

    @State private var polledStats: PlayerStatsSnapshot?
    @State private var copied = false
    @State private var copiedCount = 0
    @State private var copyResetTask: Task<Void, Never>?

    /// Backward-compatible initializer (accepts optional `controller` for off-main async polling & full error report).
    init(
        stats: PlayerStatsSnapshot,
        controller: PolarPlayerController? = nil,
        onClose: @escaping () -> Void
    ) {
        self.initialStats = stats
        self.controller = controller
        self.onClose = onClose
    }

    /// Async self-polling initializer fetching telemetry via `await controller.collectStatsAsync()`.
    init(
        controller: PolarPlayerController,
        onClose: @escaping () -> Void
    ) {
        self.initialStats = nil
        self.controller = controller
        self.onClose = onClose
    }

    private var stats: PlayerStatsSnapshot? {
        polledStats ?? initialStats
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(PolarL10n.string("apple_player.statsForNerds", defaultValue: "Stats for Nerds"))
                    .polarText(.micro)
                    .foregroundStyle(.white.opacity(0.7))

                if let stats {
                    if stats.isExternalPlayback {
                        outputBadge("AirPlay", systemImage: "airplayvideo")
                    }
                    if stats.isPiP {
                        outputBadge("PiP", systemImage: "pip.fill")
                    }
                }

                Spacer(minLength: 8)

                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.polar(11, weight: .bold, relativeTo: .caption2))
                        .foregroundStyle(.white.opacity(0.9))
                        .frame(width: 28, height: 28)
                        .background(Color.white.opacity(0.14), in: Circle())
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(-8)
                .accessibilityLabel(PolarL10n.string("apple_player.a11yCloseStats", defaultValue: "Close Stats for Nerds"))
            }

            if let stats {
                statRow(
                    PolarL10n.string("apple_player.statsEngine", defaultValue: "Engine"),
                    "\(stats.engine.rawValue)\(stats.container.map { " · \($0)" } ?? "")"
                )
                if let source = stats.sourceLabel, !source.isEmpty {
                    statRow(
                        PolarL10n.string("apple_player.statsSource", defaultValue: "Source"),
                        SourceRedactor.maskText(CoreDiagnostics.redact(source))
                    )
                }
                if let video = videoLine(for: stats) {
                    statRow(PolarL10n.string("apple_player.statsVideo", defaultValue: "Video"), video)
                }
                if let color = colorLine(for: stats) {
                    statRow(PolarL10n.string("apple_player.statsColor", defaultValue: "Color"), color)
                }
                if let hw = stats.hwdec {
                    statRow(PolarL10n.string("apple_player.statsDecode", defaultValue: "Decode"), hw)
                }
                if let audio = audioLine(for: stats) {
                    statRow(L10n.Player.audio, audio)
                }
                statRow(
                    PolarL10n.string("apple_player.statsCache", defaultValue: "Cache"),
                    PolarL10n.format(
                        "apple_player.statsCacheAhead",
                        defaultValue: "%1$@s ahead · %2$@x",
                        String(format: "%.1f", stats.cacheSeconds ?? 0),
                        String(format: "%.2f", stats.speed)
                    )
                )
                statRow(
                    PolarL10n.string("apple_player.statsDrops", defaultValue: "Drops"),
                    "VO \(stats.droppedFrames) · Dec \(stats.decoderDroppedFrames)"
                        + (stats.avSyncMs.map { String(format: " · Sync %+.0fms", $0) } ?? "")
                )

                HStack {
                    Button {
                        copyDetails(for: stats)
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: copied ? "checkmark" : "doc.on.doc")
                                .font(.polar(11, weight: .semibold, relativeTo: .caption2))
                            Text(copied ? L10n.Common.copied : PolarL10n.string("apple_player.copyDetails", defaultValue: "Copy Details"))
                                .polarText(.caption)
                        }
                        .foregroundStyle(copied ? PolarColors.onArtworkPillInk : .white)
                        .padding(.horizontal, 12)
                        .frame(height: 32)
                        .background(
                            copied ? PolarColors.onArtworkPillLight : Color.white.opacity(0.12),
                            in: Capsule()
                        )
                        .overlay(
                            Capsule()
                                .strokeBorder(copied ? Color.clear : Color.white.opacity(0.16), lineWidth: 0.75)
                        )
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(PolarL10n.string("apple_player.a11yCopyPlaybackDetails", defaultValue: "Copy redacted playback details"))

                    Spacer(minLength: 0)
                }
                .padding(.top, 0)
            } else {
                HStack(spacing: 8) {
                    ProgressView()
                        .controlSize(.mini)
                        .tint(.white)
                    Text(PolarL10n.string("apple_player.collectingTelemetry", defaultValue: "Collecting telemetry…"))
                        .polarText(.caption)
                        .foregroundStyle(.white.opacity(0.72))
                }
                .padding(.vertical, 4)
            }
        }
        .padding(12)
        .frame(maxWidth: 332, alignment: .leading)
        .background {
            PlayerPanelSurface(style: .rightPanel)
        }
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.white.opacity(0.16), lineWidth: 0.75)
        )
        .environment(\.colorScheme, .dark)
        .preferredColorScheme(.dark)
        .sensoryFeedback(.selection, trigger: copiedCount)
        .task(id: controller.map(ObjectIdentifier.init)) {
            guard let controller else { return }
            while !Task.isCancelled {
                let fresh = await controller.collectStatsAsync()
                if Task.isCancelled { break }
                polledStats = fresh
                try? await Task.sleep(for: .seconds(1))
            }
        }
        .onDisappear {
            copyResetTask?.cancel()
            copyResetTask = nil
        }
    }

    private func outputBadge(_ label: String, systemImage: String) -> some View {
        HStack(spacing: 3) {
            Image(systemName: systemImage)
                .font(.polar(9.5, weight: .bold, relativeTo: .caption2))
            Text(label)
                .font(.polar(10, weight: .bold, relativeTo: .caption2))
        }
        .foregroundStyle(.white)
        .padding(.horizontal, 7)
        .padding(.vertical, 2.5)
        .background(Color.white.opacity(0.14), in: Capsule())
        .overlay(Capsule().strokeBorder(Color.white.opacity(0.24), lineWidth: 0.75))
    }

    private func videoLine(for stats: PlayerStatsSnapshot) -> String? {
        let parts: [String] = [
            stats.videoCodec?.uppercased(),
            stats.resolution,
            stats.fps,
            stats.videoBitrateKbps.map { "\($0) kbps" },
        ].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func colorLine(for stats: PlayerStatsSnapshot) -> String? {
        let parts: [String] = [stats.pixelFormat, stats.colorSpace].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func audioLine(for stats: PlayerStatsSnapshot) -> String? {
        let parts: [String] = [
            stats.audioCodec?.uppercased(),
            stats.audioChannels,
            stats.formattedAudioSampleRate,
            stats.audioBitrateKbps.map { "\($0) kbps" },
        ].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func statRow(_ key: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(key)
                .font(.polar(10.5, weight: .semibold, relativeTo: .caption2).monospacedDigit())
                .foregroundStyle(PolarColors.onArtworkTertiary)
                .frame(minWidth: 48, alignment: .leading)
            Text(value)
                .font(.polar(11, weight: .medium, relativeTo: .caption2).monospacedDigit())
                .foregroundStyle(PolarColors.onArtworkInk)
                .lineLimit(1)
                .truncationMode(.tail)
        }
    }

    private func copyDetails(for stats: PlayerStatsSnapshot) {
        var sections: [String] = []
        if let controller {
            sections.append(controller.redactedErrorReport())
        } else {
            sections.append("Polarity iOS Playback Stats")
            sections.append("Engine: \(stats.engine.rawValue)")
        }

        var telemetry: [String] = []
        if let container = stats.container { telemetry.append("Container: \(container)") }
        if let video = videoLine(for: stats) { telemetry.append("Video: \(video)") }
        if let color = colorLine(for: stats) { telemetry.append("Color: \(color)") }
        if let hw = stats.hwdec { telemetry.append("Decode: \(hw)") }
        if let audio = audioLine(for: stats) { telemetry.append("Audio: \(audio)") }
        telemetry.append(String(format: "Cache: %.1fs ahead · %.2fx", stats.cacheSeconds ?? 0, stats.speed))
        let syncText = stats.avSyncMs.map { String(format: " · Sync %+.0fms", $0) } ?? ""
        telemetry.append("Drops: VO \(stats.droppedFrames) · Dec \(stats.decoderDroppedFrames)\(syncText)")
        if stats.isExternalPlayback { telemetry.append("Output: AirPlay") }
        if stats.isPiP { telemetry.append("Output: Picture in Picture") }
        if let source = stats.sourceLabel, !source.isEmpty {
            telemetry.append("Source Label: \(source)")
        }
        sections.append(telemetry.joined(separator: "\n"))

        let redacted = SourceRedactor.maskText(CoreDiagnostics.redact(sections.joined(separator: "\n")))
        UIPasteboard.general.string = redacted
        copiedCount += 1
        copied = true
        copyResetTask?.cancel()
        copyResetTask = Task { @MainActor in
            try? await Task.sleep(for: .seconds(1.8))
            if !Task.isCancelled { copied = false }
        }
    }
}

// MARK: - Netflix Ultra-Slim Brightness & Volume Bar

/// Netflix-styled ultra-slim vertical brightness / volume indicator (`IMG_3003.PNG`):
/// an outlined icon directly above a 4.5pt white-filled rounded track with zero borders or percent bubble.
/// Supports direct dragging inside an invisible 44pt touch rail when `onDrag` is provided.
private struct LevelBarTrackFrameKey: PreferenceKey {
    static let defaultValue: CGRect = .zero
    static func reduce(value: inout CGRect, nextValue: () -> CGRect) {
        let next = nextValue()
        if next.height > 0 { value = next }
    }
}

struct NetflixVerticalLevelBar: View {
    enum Side { case left, right }
    let side: Side
    let level: Double
    let icon: String
    var trackHeight: CGFloat = 134
    var onDrag: ((Double) -> Void)? = nil
    var onDragStateChanged: ((Bool) -> Void)? = nil

    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @GestureState private var isGestureActive = false
    @State private var isDragging = false
    @State private var measuredTrackFrame: CGRect = .zero

    private var clampedLevel: Double {
        min(max(level, 0.0), 1.0)
    }

    var body: some View {
        VStack(spacing: 11) {
            Image(systemName: icon)
                .font(.polar(19.5, weight: .medium, relativeTo: .title3))
                .foregroundStyle(PolarColors.onArtworkInk)
                .shadow(color: Color.black.opacity(0.45), radius: 3, y: 1)

            ZStack(alignment: .bottom) {
                Capsule()
                    .fill(PolarColors.onArtworkInk.opacity(0.30))
                Rectangle()
                    .fill(PolarColors.progress)
                    .frame(height: trackHeight * clampedLevel)
            }
            .frame(width: 4.5, height: trackHeight)
            .clipShape(Capsule())
            .shadow(color: Color.black.opacity(0.35), radius: 3, y: 1)
            .background {
                GeometryReader { trackGeo in
                    Color.clear.preference(
                        key: LevelBarTrackFrameKey.self,
                        value: trackGeo.frame(in: .named("NetflixLevelBarSpace"))
                    )
                }
            }
            .animation(reduceMotion || isDragging ? nil : .easeOut(duration: 0.14), value: clampedLevel)
        }
        .frame(width: 44)
        .coordinateSpace(name: "NetflixLevelBarSpace")
        .onPreferenceChange(LevelBarTrackFrameKey.self) { frame in
            if abs(frame.minY - measuredTrackFrame.minY) > 0.5 || abs(frame.height - measuredTrackFrame.height) > 0.5 {
                measuredTrackFrame = frame
            }
        }
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 0, coordinateSpace: .named("NetflixLevelBarSpace"))
                .updating($isGestureActive) { _, state, _ in
                    state = true
                }
                .onChanged { value in
                    guard let onDrag else { return }
                    if !isDragging {
                        isDragging = true
                        onDragStateChanged?(true)
                    }
                    let trackTop = measuredTrackFrame.height > 1 ? measuredTrackFrame.minY : 33
                    let effectiveHeight = measuredTrackFrame.height > 1 ? measuredTrackFrame.height : max(trackHeight, 1)
                    let normalized = 1.0 - Double((value.location.y - trackTop) / max(effectiveHeight, 1))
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
        .onChange(of: isGestureActive) { _, active in
            if !active && isDragging {
                isDragging = false
                onDragStateChanged?(false)
            }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active && isDragging {
                isDragging = false
                onDragStateChanged?(false)
            }
        }
        .accessibilityElement()
        .accessibilityLabel(
            side == .left
                ? PolarL10n.string("apple_player.brightness", defaultValue: "Brightness")
                : PolarL10n.string("apple_player.volume", defaultValue: "Volume")
        )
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
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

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
                    .font(.polar(22, weight: .bold, relativeTo: .title2).monospacedDigit())
                    .foregroundStyle(PolarColors.onArtworkInk)
                    .lineLimit(1)
                    .minimumScaleFactor(0.85)

                Image(systemName: "arrow.right")
                    .font(.polar(16, weight: .bold, relativeTo: .headline))
                    .foregroundStyle(PolarColors.onArtworkInk)
                    .rotation3DEffect(.degrees(isBackward ? 180 : 0), axis: (x: 0, y: 1, z: 0))
                    .animation(reduceMotion ? nil : .spring(duration: 0.22, bounce: 0.12), value: isBackward)
            }

            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(PolarColors.onArtworkInk.opacity(0.28))
                    Capsule()
                        .fill(PolarColors.progress)
                        .frame(width: targetSeconds > 0 ? max(2.5, geo.size.width * CGFloat(fraction)) : 0)
                }
            }
            .frame(height: 2.5)

            HStack(spacing: 0) {
                Text(PlaybackTimeFormat.clock(targetSeconds))
                    .font(.polar(12.5, weight: .semibold, relativeTo: .caption).monospacedDigit())
                    .foregroundStyle(PolarColors.onArtworkInk)
                    .lineLimit(1)
                Spacer(minLength: 8)
                Text(PlaybackTimeFormat.clock(durationSeconds))
                    .font(.polar(12.5, weight: .medium, relativeTo: .caption).monospacedDigit())
                    .foregroundStyle(PolarColors.onArtworkTertiary)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .frame(width: cardWidth)
        .background(
            reduceTransparency ? PlayerPanelPalette.solidFallback : Color.black.opacity(0.18),
            in: RoundedRectangle(cornerRadius: 20, style: .continuous)
        )
        .polarGlass(in: RoundedRectangle(cornerRadius: 20, style: .continuous), onArtwork: true)
        // Pin seek direction arrow, mini progress bar, and timestamps to LTR under RTL locales.
        .environment(\.layoutDirection, .leftToRight)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            isBackward
                ? PolarL10n.format("apple_player.a11ySeekBackward", defaultValue: "Seek backward %1$@", PlaybackTimeFormat.clock(abs(deltaSeconds)))
                : PolarL10n.format("apple_player.a11ySeekForward", defaultValue: "Seek forward %1$@", PlaybackTimeFormat.clock(abs(deltaSeconds)))
        )
        .accessibilityValue(PlaybackTimeFormat.clock(targetSeconds))
    }
}

// MARK: - Right-Docked Watch Party Side Panel

/// Right-docked frosted Watch Party drawer (`rgba(22,22,22,0.86)` + `.ultraThinMaterial` + `rgba(40,40,40,0.80)`
/// dim veil, solid `#161618` under Reduce Transparency): keeps participant status, host moderation,
/// room errors, live chat (240-char limit), and quick reactions off the video & left brightness rail.
struct PlayerWatchPartyPanel: View {
    @Bindable var model: AppModel
    private let currentPositionProvider: () -> Double
    let onOpenSettings: () -> Void
    let onClose: () -> Void

    init(
        model: AppModel,
        currentPosition: Double,
        onOpenSettings: @escaping () -> Void,
        onClose: @escaping () -> Void
    ) {
        self._model = Bindable(wrappedValue: model)
        self.currentPositionProvider = { currentPosition }
        self.onOpenSettings = onOpenSettings
        self.onClose = onClose
    }

    init(
        model: AppModel,
        currentPositionProvider: @escaping () -> Double,
        onOpenSettings: @escaping () -> Void,
        onClose: @escaping () -> Void
    ) {
        self._model = Bindable(wrappedValue: model)
        self.currentPositionProvider = currentPositionProvider
        self.onOpenSettings = onOpenSettings
        self.onClose = onClose
    }

    private static let maxChatLength = 240

    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.polarAccent) private var accentColor
    @State private var draft = ""
    @State private var copiedCode = false
    @State private var copyCodeTask: Task<Void, Never>?
    @State private var hapticCount = 0
    @State private var memberToPromote: PartyMemberInfo?
    @State private var memberToKick: PartyMemberInfo?
    @FocusState private var composerFocused: Bool

    private var party: PartySnapshot? { model.watchParty.state }

    var body: some View {
        GeometryReader { geo in
            let isPortrait = geo.size.height > geo.size.width
            let drawerWidth: CGFloat = isPortrait
                ? min(geo.size.width, 420)
                : min(max(geo.size.width * 0.42, 320), 390)

            ZStack(alignment: .trailing) {
                (reduceTransparency ? Color.black.opacity(0.55) : PlayerPanelPalette.backdropScrim)
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture {
                        dismissKeyboard()
                        onClose()
                    }

                if let party {
                    drawerContent(party, collapseAuxForKeyboard: composerFocused)
                        .frame(width: drawerWidth)
                        .frame(maxHeight: .infinity)
                        .background {
                            PlayerPanelSurface(style: .rightPanel)
                                .ignoresSafeArea(edges: isPortrait && drawerWidth >= geo.size.width ? .all : [.vertical, .trailing])
                        }
                        .overlay(alignment: .leading) {
                            if !(isPortrait && drawerWidth >= geo.size.width) {
                                Rectangle()
                                    .fill(PolarColors.onArtworkHairline)
                                    .frame(width: 0.75)
                                    .ignoresSafeArea(edges: .vertical)
                            }
                        }
                }
            }
        }
        .environment(\.colorScheme, .dark)
        .preferredColorScheme(.dark)
        .sensoryFeedback(.impact(flexibility: .soft), trigger: hapticCount)
        .onChange(of: model.watchParty.isInParty) { _, active in
            if !active { onClose() }
        }
        .onDisappear {
            copyCodeTask?.cancel()
            copyCodeTask = nil
        }
        .confirmationDialog(
            PolarL10n.format(
                "apple_player.confirmMakeHostTitle",
                defaultValue: "Make %1$@ Host?",
                memberToPromote?.name ?? PolarL10n.string("apple_player.memberFallback", defaultValue: "Member")
            ),
            isPresented: Binding(
                get: { memberToPromote != nil },
                set: { if !$0 { memberToPromote = nil } }
            ),
            titleVisibility: .visible
        ) {
            if let target = memberToPromote, !isMemberDisconnected(target) {
                Button(PolarL10n.string("apple_player.makeHost", defaultValue: "Make Host")) {
                    model.watchParty.makeHost(memberId: target.id)
                    hapticCount += 1
                    memberToPromote = nil
                }
            }
            Button(L10n.Common.cancel, role: .cancel) {
                memberToPromote = nil
            }
        } message: {
            Text(
                PolarL10n.string(
                    "apple_player.confirmMakeHostMessage",
                    defaultValue: "They will control room rules and host playback actions."
                )
            )
        }
        .confirmationDialog(
            PolarL10n.format(
                "apple_player.confirmRemoveMemberTitle",
                defaultValue: "Remove %1$@ from Party?",
                memberToKick?.name ?? PolarL10n.string("apple_player.memberFallback", defaultValue: "Member")
            ),
            isPresented: Binding(
                get: { memberToKick != nil },
                set: { if !$0 { memberToKick = nil } }
            ),
            titleVisibility: .visible
        ) {
            if let target = memberToKick {
                Button(PolarL10n.string("apple_player.removeFromParty", defaultValue: "Remove from Party"), role: .destructive) {
                    model.watchParty.kick(memberId: target.id)
                    hapticCount += 1
                    memberToKick = nil
                }
            }
            Button(L10n.Common.cancel, role: .cancel) {
                memberToKick = nil
            }
        }
    }

    private func statusDotColor(_ status: PartyConnectionState) -> Color {
        switch status {
        case .live: return PolarColors.online
        case .connecting: return PolarColors.warning
        case .error: return PolarColors.danger
        }
    }

    private func roomBanner(for party: PartySnapshot) -> (message: String, isError: Bool)? {
        if let raw = party.error?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty {
            return (CoreDiagnostics.redact(raw), true)
        }
        if let sessionErr = model.watchParty.errorMessage?.trimmingCharacters(in: .whitespacesAndNewlines), !sessionErr.isEmpty {
            return (CoreDiagnostics.redact(sessionErr), true)
        }
        switch party.status {
        case .error:
            return (PolarL10n.string("apple_player.partyConnectionLost", defaultValue: "Connection lost. Reconnecting…"), true)
        case .connecting:
            return (PolarL10n.string("apple_player.partyConnectingToRoom", defaultValue: "Connecting to room…"), false)
        case .live:
            return nil
        }
    }

    private func isMemberDisconnected(_ member: PartyMemberInfo) -> Bool {
        member.status
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .caseInsensitiveCompare("Disconnected") == .orderedSame
    }

    private func drawerContent(_ party: PartySnapshot, collapseAuxForKeyboard: Bool) -> some View {
        VStack(spacing: 0) {
            // Header
            HStack(spacing: 2) {
                HStack(spacing: 7) {
                    Circle()
                        .fill(statusDotColor(party.status))
                        .frame(width: 7, height: 7)
                    Text(L10n.Social.watchParty)
                        .polarText(.headline)
                        .foregroundStyle(PolarColors.onArtworkInk)
                        .lineLimit(1)
                        .fixedSize(horizontal: true, vertical: false)
                }

                Spacer(minLength: 4)

                Button {
                    model.watchParty.setQuiet(!party.quiet)
                    hapticCount += 1
                } label: {
                    Image(systemName: party.quiet ? "bell.slash" : "bell")
                        .font(.polar(15, weight: .medium, relativeTo: .body))
                        .foregroundStyle(party.quiet ? PolarColors.onArtworkTertiary : PolarColors.onArtworkInk)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(
                    party.quiet
                        ? PolarL10n.string("apple_player.a11yUnmutePartyNotifications", defaultValue: "Unmute party notifications")
                        : PolarL10n.string("apple_player.a11yMutePartyNotifications", defaultValue: "Mute party notifications")
                )

                Button {
                    dismissKeyboard()
                    onOpenSettings()
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.polar(15, weight: .semibold, relativeTo: .body))
                        .foregroundStyle(PolarColors.onArtworkInk)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(PolarL10n.string("apple_player.a11yRoomSettings", defaultValue: "Room settings and invites"))

                Button {
                    dismissKeyboard()
                    onClose()
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(15, weight: .semibold, relativeTo: .body))
                        .foregroundStyle(PolarColors.onArtworkInk)
                        .frame(width: 32, height: 32)
                        .background(PolarColors.onArtworkFill, in: Circle())
                        .overlay(Circle().strokeBorder(PolarColors.onArtworkHairline, lineWidth: 0.75))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(PolarL10n.string("apple_player.a11yCloseWatchParty", defaultValue: "Close Watch Party"))
            }
            .padding(.horizontal, 14)
            .padding(.top, 8)
            .padding(.bottom, 6)

            // Room rule badges (host-only playback controls, room lock)
            if party.rules.hostOnlyControl || party.rules.locked {
                HStack(spacing: 6) {
                    if party.rules.hostOnlyControl {
                        HStack(spacing: 4) {
                            Image(systemName: "crown.fill")
                                .font(.polar(9.5, weight: .bold, relativeTo: .caption2))
                            Text(PolarL10n.string("apple_player.hostOnlyControlsBadge", defaultValue: "Host-Only Controls"))
                                .font(.polar(11, weight: .semibold, relativeTo: .caption2))
                        }
                        .foregroundStyle(PolarColors.onArtworkInk)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3.5)
                        .background(accentColor.opacity(0.22), in: Capsule())
                        .overlay(Capsule().strokeBorder(accentColor.opacity(0.65), lineWidth: 0.75))
                        .lineLimit(1)
                        .accessibilityLabel(
                            PolarL10n.string("apple_player.a11yHostOnlyControls", defaultValue: "Host-only playback controls enabled")
                        )
                    }
                    if party.rules.locked {
                        HStack(spacing: 4) {
                            Image(systemName: "lock.fill")
                                .font(.polar(9.5, weight: .bold, relativeTo: .caption2))
                            Text(PolarL10n.string("apple_player.roomLockedBadge", defaultValue: "Locked"))
                                .font(.polar(11, weight: .semibold, relativeTo: .caption2))
                        }
                        .foregroundStyle(PolarColors.warning)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3.5)
                        .background(PolarColors.warning.opacity(0.16), in: Capsule())
                        .overlay(Capsule().strokeBorder(PolarColors.warning.opacity(0.45), lineWidth: 0.75))
                        .lineLimit(1)
                        .accessibilityLabel(PolarL10n.string("apple_player.a11yRoomLocked", defaultValue: "Room locked"))
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 14)
                .padding(.bottom, 6)
            }

            // Room error / reconnecting banner
            if let banner = roomBanner(for: party) {
                HStack(spacing: 8) {
                    if banner.isError {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.polar(12, weight: .semibold, relativeTo: .caption))
                            .foregroundStyle(PolarColors.danger)
                    } else {
                        ProgressView()
                            .controlSize(.mini)
                            .tint(PolarColors.warning)
                    }
                    Text(banner.message)
                        .polarText(.caption)
                        .foregroundStyle(PolarColors.onArtworkInk)
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 11)
                .padding(.vertical, 8)
                .background(
                    (banner.isError ? PolarColors.danger : PolarColors.warning).opacity(0.16),
                    in: RoundedRectangle(cornerRadius: 10, style: .continuous)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder((banner.isError ? PolarColors.danger : PolarColors.warning).opacity(0.42), lineWidth: 0.75)
                )
                .padding(.horizontal, 14)
                .padding(.bottom, 8)
            }

            // Compact participant & sync strip (collapses while typing so keyboard never crushes chat in landscape)
            if !collapseAuxForKeyboard {
                participantsStrip(party)
            }

            // Pending join requests for host
            if party.isHost && !party.knockers.isEmpty {
                VStack(spacing: 6) {
                    ForEach(party.knockers, id: \.id) { knocker in
                        HStack(spacing: 8) {
                            ProfileAvatarView(avatarID: knocker.avatar, name: knocker.name, size: 24)
                            Text(
                                PolarL10n.format("apple_player.knockerWantsToJoin", defaultValue: "%1$@ wants to join", knocker.name)
                            )
                                .polarText(.caption)
                                .foregroundStyle(PolarColors.onArtworkInk)
                                .lineLimit(1)
                            Spacer(minLength: 4)
                            Button(PolarL10n.string("apple_player.letIn", defaultValue: "Let In")) {
                                model.watchParty.admit(memberId: knocker.id)
                                hapticCount += 1
                            }
                            .font(.polar(12, weight: .bold, relativeTo: .caption))
                            .foregroundStyle(PolarColors.onArtworkPillInk)
                            .padding(.horizontal, 12)
                            .frame(minWidth: 44, minHeight: 44)
                            .background(PolarColors.onArtworkPillLight, in: Capsule())
                            .contentShape(Rectangle())
                            .buttonStyle(.plain)

                            Button {
                                model.watchParty.deny(memberId: knocker.id)
                                hapticCount += 1
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.polar(11, weight: .bold, relativeTo: .caption2))
                                    .foregroundStyle(PolarColors.onArtworkSecondary)
                                    .frame(width: 30, height: 30)
                                    .background(PolarColors.onArtworkFill, in: Circle())
                                    .frame(width: 44, height: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(
                                PolarL10n.format("apple_player.a11yDeclineMember", defaultValue: "Decline %1$@", knocker.name)
                            )
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 2)
                        .background(PolarColors.onArtworkInk.opacity(0.08), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }
                }
                .padding(.horizontal, 14)
                .padding(.bottom, 8)
            }

            Rectangle()
                .fill(PolarColors.onArtworkHairline)
                .frame(height: 0.75)

            // Scrollable chat log with automatic scroll-to-latest
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 8) {
                        if party.chat.isEmpty && party.notes.isEmpty {
                            VStack(spacing: 6) {
                                Image(systemName: "bubble.left.and.bubble.right")
                                    .font(.polar(22, weight: .regular, relativeTo: .title2))
                                    .foregroundStyle(PolarColors.onArtworkTertiary)
                                Text(PolarL10n.string("apple_player.noMessagesYet", defaultValue: "No messages yet"))
                                    .polarText(.headline)
                                    .foregroundStyle(PolarColors.onArtworkSecondary)
                                Text(PolarL10n.string("apple_player.noMessagesPrompt", defaultValue: "Send a message or tap a reaction below."))
                                    .polarText(.caption)
                                    .foregroundStyle(PolarColors.onArtworkTertiary)
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.top, 36)
                        } else {
                            ForEach(party.notes.suffix(3), id: \.id) { note in
                                Text(
                                    note.system
                                        ? note.text
                                        : "\(note.authorName ?? PolarL10n.string("apple_player.someone", defaultValue: "Someone")) \(note.text)"
                                )
                                    .polarText(.caption)
                                    .foregroundStyle(PolarColors.onArtworkTertiary)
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
                                                .font(.polar(11, weight: .bold, relativeTo: .caption2))
                                                .foregroundStyle(PolarColors.onArtworkSecondary)
                                        }
                                        Text(msg.text)
                                            .font(.polar(13.5, weight: .regular, relativeTo: .subheadline))
                                            .foregroundStyle(PolarColors.onArtworkInk)
                                            .fixedSize(horizontal: false, vertical: true)
                                    }
                                    .padding(.horizontal, 11)
                                    .padding(.vertical, 7)
                                    .background(
                                        isMine ? accentColor.opacity(0.24) : PolarColors.onArtworkInk.opacity(0.08),
                                        in: RoundedRectangle(cornerRadius: 14, style: .continuous)
                                    )
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                                            .strokeBorder(isMine ? accentColor.opacity(0.40) : .clear, lineWidth: 0.75)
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
                .polarImmediateScrollTouches()
                .scrollDismissesKeyboard(.interactively)
                .onAppear {
                    scrollToBottom(proxy, animated: false)
                }
                .onChange(of: party.chat.last?.id) { _, _ in
                    scrollToBottom(proxy, animated: !reduceMotion)
                }
                .onChange(of: party.chat.count) { _, _ in
                    scrollToBottom(proxy, animated: !reduceMotion)
                }
                .onChange(of: party.notes.last?.id) { _, _ in
                    scrollToBottom(proxy, animated: !reduceMotion)
                }
                .onChange(of: composerFocused) { _, focused in
                    if focused {
                        scrollToBottom(proxy, animated: !reduceMotion)
                    }
                }
            }

            Rectangle()
                .fill(PolarColors.onArtworkHairline)
                .frame(height: 0.75)

            // Quick emoji reactions + 240-char bounded message composer
            VStack(spacing: 6) {
                if !collapseAuxForKeyboard {
                    HStack(spacing: 0) {
                        ForEach(partyReactions(), id: \.self) { emoji in
                            Button {
                                model.watchParty.sendReaction(emoji)
                                hapticCount += 1
                            } label: {
                                Text(emoji)
                                    .font(.polar(18, relativeTo: .title3))
                                    .frame(maxWidth: .infinity, minHeight: 44)
                                    .background(PolarColors.onArtworkInk.opacity(0.06), in: Circle())
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(PolarL10n.format("apple_player.a11yReactEmoji", defaultValue: "React %1$@", emoji))
                        }
                    }
                }

                HStack(spacing: 8) {
                    TextField(PolarL10n.string("apple_player.messagePartyPlaceholder", defaultValue: "Message party…"), text: $draft)
                        .font(.polar(14, relativeTo: .subheadline))
                        .foregroundStyle(PolarColors.onArtworkInk)
                        .focused($composerFocused)
                        .submitLabel(.send)
                        .onSubmit(send)
                        .onChange(of: draft) { _, next in
                            if next.count > Self.maxChatLength {
                                draft = String(next.prefix(Self.maxChatLength))
                            }
                        }
                        .padding(.horizontal, 13)
                        .frame(minHeight: 44)
                        .background(PolarColors.onArtworkInk.opacity(0.08), in: Capsule())
                        .overlay(
                            Capsule()
                                .strokeBorder(
                                    composerFocused ? accentColor.opacity(0.75) : PolarColors.onArtworkHairline,
                                    lineWidth: composerFocused ? 1 : 0.75
                                )
                        )

                    let canSend = !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        && draft.count <= Self.maxChatLength
                    Button(action: send) {
                        Image(systemName: "arrow.up.circle.fill")
                            .font(.polar(28, weight: .regular, relativeTo: .title2))
                            .foregroundStyle(canSend ? accentColor : PolarColors.onArtworkTertiary)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(!canSend)
                    .accessibilityLabel(PolarL10n.string("apple_player.a11ySendMessage", defaultValue: "Send message"))
                }

                if composerFocused || !draft.isEmpty {
                    HStack {
                        Spacer(minLength: 0)
                        Text("\(draft.count)/\(Self.maxChatLength)")
                            .polarText(.micro)
                            .monospacedDigit()
                            .foregroundStyle(chatCounterColor)
                            .accessibilityLabel(
                                PolarL10n.format(
                                    "apple_player.a11yCharacterCount",
                                    defaultValue: "%1$lld of %2$lld characters",
                                    Int64(draft.count),
                                    Int64(Self.maxChatLength)
                                )
                            )
                    }
                    .padding(.trailing, 52)
                    .transition(.opacity)
                }
            }
            .padding(.horizontal, 14)
            .padding(.top, 8)
            .padding(.bottom, 10)
        }
    }

    private var chatCounterColor: Color {
        if draft.count >= Self.maxChatLength { return PolarColors.danger }
        if draft.count >= 200 { return PolarColors.warning }
        return PolarColors.onArtworkTertiary
    }

    private func scrollToBottom(_ proxy: ScrollViewProxy, animated: Bool) {
        if animated && !reduceMotion {
            withAnimation(.easeOut(duration: 0.18)) {
                proxy.scrollTo("party-chat-bottom", anchor: .bottom)
            }
        } else {
            proxy.scrollTo("party-chat-bottom", anchor: .bottom)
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
                        copyCodeTask?.cancel()
                        copyCodeTask = Task { @MainActor in
                            try? await Task.sleep(for: .seconds(1.8))
                            if !Task.isCancelled { copiedCode = false }
                        }
                    } label: {
                        HStack(spacing: 5) {
                            Text(copiedCode ? L10n.Common.copied : party.code)
                                .font(.polar(12, weight: .semibold, relativeTo: .caption).monospacedDigit())
                                .environment(\.layoutDirection, copiedCode ? PolarL10n.shared.layoutDirection : .leftToRight)
                                .lineLimit(1)
                            Image(systemName: copiedCode ? "checkmark" : "doc.on.doc")
                                .font(.polar(10, weight: .semibold, relativeTo: .caption2))
                        }
                        .fixedSize()
                        .foregroundStyle(copiedCode ? accentColor : PolarColors.onArtworkInk)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(
                            copiedCode ? accentColor.opacity(0.20) : PolarColors.onArtworkFill,
                            in: Capsule()
                        )
                        .overlay(
                            Capsule()
                                .strokeBorder(copiedCode ? accentColor.opacity(0.65) : PolarColors.onArtworkHairline, lineWidth: 0.75)
                        )
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(PolarL10n.format("apple_player.a11yCopyPartyCode", defaultValue: "Copy party code %1$@", party.code))

                    ForEach(party.members, id: \.id) { member in
                        let disconnected = isMemberDisconnected(member)
                        let localizedStatus = WatchPartySession.localizedMemberStatus(member.status)
                        if party.isHost && !member.isMe {
                            Menu {
                                Section("\(member.name) · \(localizedStatus)") {
                                    if !disconnected {
                                        Button {
                                            memberToPromote = member
                                        } label: {
                                            Label(PolarL10n.string("apple_player.makeHost", defaultValue: "Make Host"), systemImage: "crown")
                                        }
                                    }
                                    Button(role: .destructive) {
                                        memberToKick = member
                                    } label: {
                                        Label(
                                            PolarL10n.string("apple_player.removeFromParty", defaultValue: "Remove from Party"),
                                            systemImage: "person.badge.minus"
                                        )
                                    }
                                }
                            } label: {
                                memberPill(member, disconnected: disconnected, showMenuChevron: true)
                            }
                            .buttonStyle(.plain)
                            .contextMenu {
                                if !disconnected {
                                    Button {
                                        memberToPromote = member
                                    } label: {
                                        Label(PolarL10n.string("apple_player.makeHost", defaultValue: "Make Host"), systemImage: "crown")
                                    }
                                }
                                Button(role: .destructive) {
                                    memberToKick = member
                                } label: {
                                    Label(
                                        PolarL10n.string("apple_player.removeFromParty", defaultValue: "Remove from Party"),
                                        systemImage: "person.badge.minus"
                                    )
                                }
                            }
                            .accessibilityLabel(
                                PolarL10n.format(
                                    "apple_player.a11yManageMember",
                                    defaultValue: "Manage %1$@, %2$@",
                                    member.name,
                                    localizedStatus
                                )
                            )
                        } else {
                            memberPill(member, disconnected: disconnected, showMenuChevron: false)
                        }
                    }

                    if let me = party.members.first(where: \.isMe), let behind = me.behindSeconds, behind > 0 {
                        Button {
                            model.watchParty.syncNow()
                            hapticCount += 1
                        } label: {
                            Label(PolarL10n.string("apple_player.syncAction", defaultValue: "Sync"), systemImage: "arrow.triangle.2.circlepath")
                                .font(.polar(12, weight: .bold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.onArtworkPillInk)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .background(PolarColors.onArtworkPillLight, in: Capsule())
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    } else if party.isHost {
                        Button {
                            model.watchParty.syncEveryone(position: currentPositionProvider())
                            hapticCount += 1
                        } label: {
                            Label(PolarL10n.string("apple_player.syncAll", defaultValue: "Sync All"), systemImage: "arrow.triangle.2.circlepath")
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.onArtworkInk)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .background(PolarColors.onArtworkFill, in: Capsule())
                                .overlay(Capsule().strokeBorder(PolarColors.onArtworkHairline, lineWidth: 0.75))
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 14)
            }
            .polarImmediateScrollTouches()

            if let pb = party.playback, pb.held {
                Label(
                    PolarL10n.string("apple_player.waitingForEveryoneToLoad", defaultValue: "Waiting for everyone to load…"),
                    systemImage: "hourglass"
                )
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.onArtworkSecondary)
                    .padding(.horizontal, 14)
            }
        }
        .padding(.bottom, 8)
    }

    private func memberPill(_ member: PartyMemberInfo, disconnected: Bool, showMenuChevron: Bool) -> some View {
        HStack(spacing: 6) {
            ProfileAvatarView(avatarID: member.avatar, name: member.name, size: 22)
                .opacity(disconnected ? 0.55 : 1)
            Text(member.isMe ? PolarL10n.string("apple_player.you", defaultValue: "You") : member.name)
                .font(.polar(12.5, weight: .semibold, relativeTo: .caption))
                .foregroundStyle(disconnected ? PolarColors.onArtworkTertiary : PolarColors.onArtworkInk)
                .lineLimit(1)
            if member.isHost {
                Image(systemName: "crown.fill")
                    .font(.polar(9, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(accentColor)
            }
            if disconnected {
                Image(systemName: "wifi.slash")
                    .font(.polar(9.5, weight: .semibold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.onArtworkTertiary)
            } else if let behind = member.behindSeconds, behind > 0 {
                Text("-\(behind)s")
                    .font(.polar(11, weight: .bold, relativeTo: .caption2).monospacedDigit())
                    .foregroundStyle(PolarColors.warning)
            }
            if showMenuChevron {
                Image(systemName: "chevron.down")
                    .font(.polar(8.5, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.onArtworkTertiary)
            }
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 5)
        .background(PolarColors.onArtworkInk.opacity(disconnected ? 0.04 : 0.08), in: Capsule())
        .overlay(
            Capsule()
                .strokeBorder(PolarColors.onArtworkHairline.opacity(disconnected ? 0.5 : 0.8), lineWidth: 0.5)
        )
        .frame(minHeight: 44)
        .contentShape(Rectangle())
    }

    private func send() {
        let trimmed = String(draft.trimmingCharacters(in: .whitespacesAndNewlines).prefix(Self.maxChatLength))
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
