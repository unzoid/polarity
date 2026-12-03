import PolarKit
import SwiftUI
import UIKit

/// Modern Polarity Netflix-styled native video player (`src/screens/Player.tsx`, `SkipTransport.tsx`,
/// `EpisodeRail.tsx`) with borderless transport, animated +/-10 skip counters, left brightness rail,
/// horizontal Episode Rail overlay, blurred-glass Sources overlay, and native tracks/tune sheets.
struct PlayerView: View {
    let initialRequest: PlaybackSessionRequest
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var controller = PolarPlayerController()
    @State private var gameController = GameControllerMonitor()
    @State private var currentRequest: PlaybackSessionRequest
    @State private var showControls = true
    @State private var mutedBeforeToggle: Double?
    @State private var touchLocked = false
    @State private var hideTask: Task<Void, Never>?

    @State private var isScrubbing = false
    @State private var scrubPosition: Double = 0
    @State private var backKick = 0
    @State private var forwardKick = 0
    @State private var brightnessLevel: Double = Double(UIScreen.main.brightness)
    @State private var dragHud: DragHud?
    @State private var dragHudHeld = false
    @State private var dragHudTask: Task<Void, Never>?
    @State private var dragStartValue: Double?
    @State private var panel: PlayerPanel?
    /// Episodes played on by themselves since the last touch (Settings → Playback → Still Watching).
    @State private var autoAdvancedInRow = 0
    @State private var askingStillWatching = false
    @State private var pendingAdvance: Episode?
    @State private var hapticCount = 0

    @State private var activeSheet: PlayerSheet?
    @State private var switchSourceRequest: SourceSheetRequest?

    /// What's open over the video (`OptionsOverlay.tsx`): every picker frosts the picture the same way.
    enum PlayerPanel: Equatable {
        case speed, tracks, options, episodes
    }

    private var showingEpisodesOverlay: Bool { panel == .episodes }

    enum PlayerSheet: String, Identifiable {
        case party

        var id: String { rawValue }
    }

    struct DragHud: Equatable {
        enum Kind { case brightness, volume }
        let kind: Kind
        let fraction: Double
    }

    init(request: PlaybackSessionRequest, model: AppModel) {
        self.initialRequest = request
        self._currentRequest = State(initialValue: request)
        self.model = model
    }

    private var displayedPosition: Double {
        isScrubbing ? scrubPosition : controller.position
    }

    private var seekStep: Int {
        max(model.settings.seekStep, 5)
    }

    private var formattedHeaderTitle: String {
        if let s = currentRequest.season, let e = currentRequest.episode {
            if let epTitle = currentRequest.episodeTitle, !epTitle.isEmpty {
                return "S\(s):E\(e) “\(epTitle)”"
            }
            return "S\(s):E\(e) · \(currentRequest.card.name)"
        }
        return currentRequest.card.name
    }

    var body: some View {
        GeometryReader { geo in
            ZStack {
                Color.black.ignoresSafeArea()

                PolarVideoSurface(surfaceView: controller.videoSurfaceView)
                    .ignoresSafeArea()

                gestureLayer(size: geo.size)

                if let error = controller.errorMessage {
                    errorOverlay(error)
                } else if controller.buffering {
                    bufferingOverlay
                }

                if touchLocked {
                    touchLockOverlay
                } else if showControls && (panel == nil || panel == .speed) {
                    controlsOverlay
                        .transition(.opacity.animation(.easeOut(duration: 0.2)))
                } else if !touchLocked && panel == nil {
                    // Hidden-controls skip-only layer: double-tap shows just the animated SkipTransport.
                    hiddenSkipLayer
                }

                watchPartyHudOverlay
                if panel == nil {
                    floatingActionOverlays
                }

                // The brightness / volume pill at the edge a finger is swiping (shown while held, and a moment after).
                if let dragHud, panel == nil {
                    HStack {
                        if dragHud.kind == .volume { Spacer() }
                        LevelHudPill(
                            side: dragHud.kind == .brightness ? .left : .right,
                            level: dragHud.fraction,
                            icon: dragHud.kind == .brightness ? "sun.max.fill" : (dragHud.fraction == 0 ? "speaker.slash.fill" : "speaker.wave.2.fill")
                        )
                        if dragHud.kind == .brightness { Spacer() }
                    }
                    .padding(.horizontal, 34)
                    .transition(.opacity.combined(with: .scale(scale: 0.94)))
                    .allowsHitTesting(false)
                }

                // Full-screen horizontal Episode Rail overlay (matching Netflix / Polarity EpisodeRail.tsx)
                if showingEpisodesOverlay {
                    PlayerEpisodeRailOverlay(
                        card: currentRequest.card,
                        episodes: currentRequest.episodes,
                        currentVideoId: currentRequest.videoId,
                        currentFraction: controller.duration > 0 ? controller.position / controller.duration : 0,
                        model: model,
                        onSelect: { ep in
                            closePanel()
                            openEpisodeSources(ep)
                        },
                        onClose: closePanel
                    )
                    .transition(.opacity.animation(.easeOut(duration: 0.2)))
                    .zIndex(30)
                }

                switch panel {
                case .speed:
                    PlayerSpeedSheet(controller: controller, onClose: closePanel)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                        .zIndex(30)
                case .tracks:
                    PlayerTracksPanel(controller: controller, model: model, isAnime: currentRequest.isAnime, onClose: closePanel)
                        .transition(.opacity)
                        .zIndex(30)
                case .options:
                    PlayerOptionsPanel(
                        controller: controller,
                        onSwitchSource: {
                            closePanel()
                            switchSourceRequest = makeSourceSwitchRequest()
                        },
                        onClose: closePanel
                    )
                    .transition(.opacity)
                    .zIndex(30)
                case .episodes, .none:
                    EmptyView()
                }
            }
        }
        .statusBarHidden(!showControls)
        .persistentSystemOverlays(.hidden)
        .preferredColorScheme(.dark)
        .onAppear {
            brightnessLevel = Double(UIScreen.main.brightness)
            controller.preferences = model.settings.playerPreferences(isAnime: currentRequest.isAnime)
            controller.start(request: currentRequest, client: model.client)
            if model.watchParty.isInParty {
                model.watchParty.attachPlayer(controller, videoId: currentRequest.videoId)
            }
            gameController.onAction = { action in
                handleExternalAction(action)
            }
            gameController.start()
            scrobble(action: .start)
            scheduleAutoHide()
        }
        .onDisappear {
            hideTask?.cancel()
            gameController.stop()
            scrobble(action: .stop)
            model.watchParty.detachPlayer()
            controller.close()
        }
        .focusable()
        .onKeyPress(.space) {
            controller.togglePause()
            return .handled
        }
        .onKeyPress(.leftArrow) {
            triggerSeek(direction: .back)
            return .handled
        }
        .onKeyPress(.rightArrow) {
            triggerSeek(direction: .forward)
            return .handled
        }
        .onKeyPress(.upArrow) {
            controller.setVolume(min(150, controller.volume + 10))
            return .handled
        }
        .onKeyPress(.downArrow) {
            controller.setVolume(max(0, controller.volume - 10))
            return .handled
        }
        .onKeyPress(.escape) {
            if panel != nil {
                closePanel()
            } else {
                controller.close()
                dismiss()
            }
            return .handled
        }
        .onKeyPress(characters: CharacterSet(charactersIn: "mMpP")) { press in
            let ch = press.characters.lowercased()
            if ch == "m" {
                toggleMute()
                return .handled
            } else if ch == "p" {
                activeSheet = .party
                return .handled
            }
            return .ignored
        }
        .onChange(of: controller.paused) { _, isPaused in
            scrobble(action: isPaused ? .pause : .start)
        }
        .onChange(of: model.watchParty.isInParty) { _, active in
            if active {
                model.watchParty.attachPlayer(controller, videoId: currentRequest.videoId)
            } else {
                model.watchParty.detachPlayer()
            }
        }
        .onChange(of: controller.upNextRemaining) { _, remaining in
            if remaining == 0, let nextEp = currentRequest.nextEpisode {
                autoAdvance(to: nextEp)
            }
        }
        .onChange(of: controller.speed) { _, speed in
            // Settings → Playback → Remember Playback Speed: the speed picked becomes the default.
            guard model.settings.rememberSpeed, abs(model.settings.playbackSpeed - speed) > 0.001 else { return }
            var next = model.settings
            next.playbackSpeed = speed
            model.saveSettings(next)
        }
        .overlay {
            if askingStillWatching {
                stillWatchingPrompt
                    .transition(.opacity)
                    .zIndex(60)
            }
        }
        .sheet(item: $activeSheet) { sheet in
            Group {
                switch sheet {
                case .party:
                    WatchPartySheetView(
                        model: model,
                        currentMedia: currentPartyMedia,
                        currentPosition: controller.position,
                        currentPaused: controller.paused
                    )
                }
            }
            .presentationDetents([.medium, .large])
            .presentationDragIndicator(.visible)
            .preferredColorScheme(.dark)
            .tint(PolarColors.accent)
        }
        .fullScreenCover(item: $switchSourceRequest) { req in
            SourcesOverlayView(
                request: req,
                model: model,
                currentSourceURL: currentRequest.source.url
            ) { chosen in
                switchSourceRequest = nil
                let nextReq = PlaybackSessionRequest(
                    card: req.card,
                    videoId: req.videoId,
                    subtitle: req.subtitle,
                    season: req.season,
                    episode: req.episode,
                    episodeTitle: req.episodeTitle,
                    source: chosen,
                    resumeAt: req.videoId == currentRequest.videoId ? max(0, controller.position) : 0,
                    episodes: currentRequest.episodes,
                    isAnime: currentRequest.isAnime
                )
                let sameVideo = req.videoId == currentRequest.videoId
                currentRequest = nextReq
                controller.start(request: nextReq, client: model.client, fresh: !sameVideo)
            }
        }
    }

    // MARK: Gesture Layer

    /// The clock under the timeline's end (the elapsed time is under its start).
    private var trailingClock: String {
        let remaining = max(0, controller.duration - displayedPosition)
        switch model.settings.timeDisplay {
        case "elapsed", "total": return PlaybackTimeFormat.clock(controller.duration)
        case "endsAt": return clockText
        default: return "-" + PlaybackTimeFormat.clock(remaining)
        }
    }

    private var clockText: String {
        let remaining = max(0, controller.duration - displayedPosition)
        switch model.settings.timeDisplay {
        case "elapsed", "total":
            return "\(PlaybackTimeFormat.clock(displayedPosition)) / \(PlaybackTimeFormat.clock(controller.duration))"
        case "endsAt":
            guard controller.duration > 0 else { return PlaybackTimeFormat.clock(remaining) }
            let end = Date().addingTimeInterval(remaining / max(controller.speed, 0.1))
            return "Ends at \(end.formatted(date: .omitted, time: .shortened))"
        default:
            return PlaybackTimeFormat.clock(remaining)
        }
    }

    private func cycleTimeDisplay() {
        let order = ["remaining", "elapsed", "endsAt"]
        let at = order.firstIndex(of: model.settings.timeDisplay == "total" ? "elapsed" : model.settings.timeDisplay) ?? 0
        var next = model.settings
        next.timeDisplay = order[(at + 1) % order.count]
        model.saveSettings(next)
        UISelectionFeedbackGenerator().selectionChanged()
    }

    private func gestureLayer(size: CGSize) -> some View {
        Color.clear
            .contentShape(Rectangle())
            .onTapGesture(count: 2) { location in
                guard !touchLocked else { return }
                triggerSeek(direction: location.x < size.width / 2 ? .back : .forward)
            }
            .onTapGesture(count: 1) {
                autoAdvancedInRow = 0
                guard !touchLocked else { return }
                if panel == .speed {
                    closePanel()
                    return
                }
                withAnimation(.easeOut(duration: 0.2)) {
                    showControls.toggle()
                }
                if showControls {
                    scheduleAutoHide()
                }
            }
            .gesture(
                DragGesture(minimumDistance: 24)
                    .onChanged { value in
                        guard !touchLocked else { return }
                        let absY = abs(value.translation.height)
                        let absX = abs(value.translation.width)
                        guard absY > absX else { return }
                        let deltaFraction = Double(-value.translation.height) / max(Double(size.height) * 0.6, 200)
                        if value.startLocation.x < size.width * 0.45 {
                            let base = dragStartValue ?? brightnessLevel
                            if dragStartValue == nil { dragStartValue = base }
                            let next = min(max(base + deltaFraction, 0.0), 1.0)
                            brightnessLevel = next
                            UIScreen.main.brightness = CGFloat(next)
                            showLevelHud(DragHud(kind: .brightness, fraction: next))
                        } else if value.startLocation.x > size.width * 0.55 {
                            let base = dragStartValue ?? (controller.volume / 150.0)
                            if dragStartValue == nil { dragStartValue = base }
                            let next = min(max(base + deltaFraction, 0.0), 1.0)
                            controller.setVolume(next * 150.0)
                            showLevelHud(DragHud(kind: .volume, fraction: next))
                        }
                    }
                    .onEnded { _ in
                        dragStartValue = nil
                        releaseLevelHud()
                    }
            )
            .simultaneousGesture(
                MagnifyGesture()
                    .onEnded { value in
                        guard !touchLocked else { return }
                        var next = controller.tune
                        next.zoomFill = value.magnification > 1.05
                        controller.applyTune(next)
                        hapticCount += 1
                    }
            )
            .sensoryFeedback(.impact(flexibility: .soft), trigger: hapticCount)
    }

    private func triggerSeek(direction: SkipTransportButton.Direction) {
        let delta = direction == .back ? -Double(seekStep) : Double(seekStep)
        controller.seek(by: delta)
        hapticCount += 1
        if direction == .back {
            backKick += 1
        } else {
            forwardKick += 1
        }
        if showControls {
            scheduleAutoHide()
        }
    }

    // MARK: Netflix / Polarity Controls Overlay

    private var controlsOverlay: some View {
        ZStack {
            // Soft top & bottom gradient scrims
            VStack(spacing: 0) {
                LinearGradient(
                    colors: [Color.black.opacity(0.74), .clear],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 112)
                .ignoresSafeArea(edges: .top)

                Spacer()

                LinearGradient(
                    colors: [.clear, Color.black.opacity(0.84)],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 150)
                .ignoresSafeArea(edges: .bottom)
            }
            .allowsHitTesting(false)

            VStack(spacing: 0) {
                // Top Bar: clean borderless X + Title on left; Watch Party, AirPlay, Tune, Lock on right
                HStack(spacing: 14) {
                    Button {
                        controller.close()
                        dismiss()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.polar(20, weight: .medium))
                            .foregroundStyle(.white)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("player.close")

                    Text(formattedHeaderTitle)
                        .font(.polar(15, weight: .semibold))
                        .foregroundStyle(.white)
                        .lineLimit(1)

                    Spacer()

                    Button {
                        activeSheet = .party
                    } label: {
                        if let party = model.watchParty.state {
                            HStack(spacing: 5) {
                                Circle()
                                    .fill(party.status == .live ? Color.green : Color.orange)
                                    .frame(width: 7, height: 7)
                                Image(systemName: "person.2.fill")
                                    .font(.polar(13, weight: .semibold))
                                Text("\(party.members.count)")
                                    .font(.polar(.caption).monospacedDigit().weight(.bold))
                            }
                            .foregroundStyle(.white)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .background(Color.white.opacity(0.14), in: Capsule())
                        } else {
                            Image(systemName: "person.2")
                                .font(.polar(18, weight: .medium))
                                .foregroundStyle(.white)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Watch Party")

                    AirPlayRoutePicker()
                        .frame(width: 44, height: 44)

                    Button {
                        openPanel(.options)
                    } label: {
                        Image(systemName: "slider.horizontal.3")
                            .font(.polar(18, weight: .medium))
                            .foregroundStyle(.white)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Options")

                    Button {
                        touchLocked = true
                        showControls = false
                    } label: {
                        Image(systemName: "lock.open")
                            .font(.polar(18, weight: .medium))
                            .foregroundStyle(.white)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Lock Controls")
                }
                .padding(.horizontal, 20)
                .padding(.top, 12)

                Spacer()

                // Center Row: Left vertical brightness rail + Center Netflix/Polarity transport
                ZStack {
                    HStack(spacing: 56) {
                        SkipTransportButton(
                            direction: .back,
                            seconds: seekStep,
                            kick: backKick,
                            onlyWhenActive: false
                        ) {
                            triggerSeek(direction: .back)
                        }

                        Button {
                            controller.togglePause()
                            hapticCount += 1
                            scheduleAutoHide()
                        } label: {
                            Image(systemName: controller.paused ? "play.fill" : "pause.fill")
                                .font(.polar(46, weight: .regular))
                                .foregroundStyle(.white)
                                .frame(width: 76, height: 76)
                                .contentShape(Rectangle())
                                .contentTransition(.symbolEffect(.replace))
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("player.playpause")

                        SkipTransportButton(
                            direction: .forward,
                            seconds: seekStep,
                            kick: forwardKick,
                            onlyWhenActive: false
                        ) {
                            triggerSeek(direction: .forward)
                        }
                    }
                }

                Spacer()

                // Bottom Bar: Inline speed selector (optional) + Scrubber + Borderless action strip
                VStack(spacing: 12) {
                    scrubberRow

                    bottomActionRow
                }
                .opacity(panel == .speed ? 0 : 1)
                .allowsHitTesting(panel != .speed)
                .padding(.horizontal, 22)
                .padding(.bottom, 16)
            }
        }
    }

    private var hiddenSkipLayer: some View {
        HStack(spacing: 140) {
            SkipTransportButton(
                direction: .back,
                seconds: seekStep,
                kick: backKick,
                onlyWhenActive: true
            ) {
                triggerSeek(direction: .back)
            }

            SkipTransportButton(
                direction: .forward,
                seconds: seekStep,
                kick: forwardKick,
                onlyWhenActive: true
            ) {
                triggerSeek(direction: .forward)
            }
        }
        .allowsHitTesting(false)
    }

    // MARK: Sleek Scrubber with Remaining Time Inline

    /// The timeline, as Apple's players draw it (`PlayerScrubber`): dragging previews the position; letting go
    /// seeks.
    private var scrubberRow: some View {
        PlayerScrubber(
            position: min(max(displayedPosition, 0), max(controller.duration, 0)),
            duration: controller.duration,
            step: Double(seekStep),
            trailing: trailingClock,
            onTrailingTap: cycleTimeDisplay,
            onBegin: {
                scrubPosition = controller.position
                isScrubbing = true
                hideTask?.cancel()
            },
            onChange: { scrubPosition = $0 },
            onEnd: { target in
                scrubPosition = target
                controller.seek(to: target)
                isScrubbing = false
                scheduleAutoHide()
            }
        )
    }

    // MARK: Clean Borderless Bottom Action Strip (Netflix / Polarity style)

    /// One of the strip's actions: its icon, its full and short names, and whether it's in use.
    private struct BottomAction: Identifiable {
        let id: String
        let icon: String
        let title: String
        let short: String
        var active = false
        let run: () -> Void
    }

    private var bottomActions: [BottomAction] {
        var list = [
            BottomAction(
                id: "speed",
                icon: "gauge.with.dots.needle.67percent",
                title: String(format: "Speed (%gx)", controller.speed),
                short: String(format: "%gx", controller.speed),
                active: abs(controller.speed - 1.0) > 0.01
            ) { openPanel(.speed) },
        ]
        if !currentRequest.episodes.isEmpty {
            list.append(BottomAction(id: "episodes", icon: "rectangle.stack", title: "Episodes", short: "Episodes") { openPanel(.episodes) })
        }
        list.append(BottomAction(id: "tracks", icon: "captions.bubble", title: "Audio & Subtitles", short: "Audio & Subs") { openPanel(.tracks) })
        list.append(BottomAction(id: "sources", icon: "square.stack.3d.up", title: "Sources", short: "Sources") {
            switchSourceRequest = makeSourceSwitchRequest()
        })
        if let nextEp = currentRequest.nextEpisode {
            list.append(BottomAction(id: "next", icon: "forward.end", title: "Next Episode", short: "Next") { openEpisodeSources(nextEp) })
        }
        return list
    }

    /// Speed, Episodes, Audio & Subtitles, Sources and Next Episode, centred under the timeline as Netflix's
    /// are: full names when they fit, then short ones, then each name under its icon (a phone held upright).
    private var bottomActionRow: some View {
        let actions = bottomActions
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 30) {
                ForEach(actions) { inlineAction($0, title: $0.title) }
            }
            .frame(maxWidth: .infinity)
            HStack(spacing: 20) {
                ForEach(actions) { inlineAction($0, title: $0.short) }
            }
            .frame(maxWidth: .infinity)
            HStack(spacing: 0) {
                ForEach(actions) { stackedAction($0) }
            }
            .frame(maxWidth: .infinity)
        }
    }

    private func inlineAction(_ action: BottomAction, title: String) -> some View {
        Button(action: action.run) {
            HStack(spacing: 7) {
                Image(systemName: action.icon)
                    .font(.polar(16, weight: .medium))
                Text(title)
                    .font(.polar(13.5, weight: .semibold))
                    .contentTransition(.numericText())
            }
            .foregroundStyle(action.active ? PolarColors.accent : .white.opacity(0.92))
            .fixedSize()
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(PlayerActionPressStyle())
        .accessibilityLabel(action.title)
    }

    private func stackedAction(_ action: BottomAction) -> some View {
        Button(action: action.run) {
            VStack(spacing: 5) {
                Image(systemName: action.icon)
                    .font(.polar(18, weight: .medium))
                    .frame(height: 22)
                Text(action.short)
                    .font(.polar(11, weight: .semibold))
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                    .contentTransition(.numericText())
            }
            .foregroundStyle(action.active ? PolarColors.accent : .white.opacity(0.92))
            .frame(maxWidth: .infinity, minHeight: 48)
            .contentShape(Rectangle())
        }
        .buttonStyle(PlayerActionPressStyle())
        .accessibilityLabel(action.title)
    }

    // MARK: Watch Party HUD & Scrobbling

    private var currentPartyMedia: PartyMediaInfo {
        let label = currentRequest.subtitle.map { "\($0) · \(currentRequest.card.name)" } ?? currentRequest.card.name
        return PartyMediaInfo(
            kind: currentRequest.card.kind,
            metaId: currentRequest.card.id,
            videoId: currentRequest.videoId,
            label: label,
            releaseHint: currentRequest.source.text.split(separator: "\n").first.map(String.init),
            url: nil
        )
    }

    @ViewBuilder
    private var watchPartyHudOverlay: some View {
        if let party = model.watchParty.state, !touchLocked, !showingEpisodesOverlay {
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .top) {
                    VStack(alignment: .leading, spacing: 6) {
                        if let pb = party.playback, pb.held {
                            Label("Waiting for everyone to load…", systemImage: "hourglass")
                                .font(.polar(.caption, weight: .semibold))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 12)
                                .padding(.vertical, 7)
                                .polarGlass(in: Capsule())
                        }

                        if let me = party.members.first(where: \.isMe), let behind = me.behindSeconds {
                            Button {
                                model.watchParty.syncNow()
                            } label: {
                                Label("\(behind)s behind · Sync Now", systemImage: "arrow.triangle.2.circlepath")
                                    .font(.polar(.caption, weight: .semibold))
                                    .foregroundStyle(.white)
                            }
                            .buttonStyle(PolarGlassButtonStyle())
                        }

                        ForEach(party.notes, id: \.id) { note in
                            Text(note.system ? note.text : "\(note.authorName ?? "Someone") \(note.text)")
                                .font(.polar(.caption, weight: .medium))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 5)
                                .polarGlass(in: Capsule())
                        }
                    }

                    Spacer()

                    if !party.reactions.isEmpty {
                        VStack(alignment: .trailing, spacing: 4) {
                            ForEach(party.reactions.suffix(5), id: \.id) { r in
                                HStack(spacing: 4) {
                                    Text(r.emoji)
                                        .font(.polar(.title2))
                                    if let who = r.authorName {
                                        Text(who)
                                            .font(.polar(.caption2, weight: .semibold))
                                            .foregroundStyle(.white.opacity(0.85))
                                    }
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 4)
                                .polarGlass(in: Capsule())
                            }
                        }
                    }
                }
                .padding(.top, showControls ? 68 : 18)
                .padding(.horizontal, PolarSpacing.md)

                Spacer()
            }
            .allowsHitTesting(true)
        }
    }

    private func scrobble(action: ScrobbleEventKind) {
        guard let client = model.client else { return }
        guard !currentRequest.card.id.hasPrefix("local:") else { return }
        let pct = controller.duration > 0 ? min(max((controller.position / controller.duration) * 100.0, 0), 100) : 0
        let input = ScrobbleInput(
            kind: currentRequest.card.kind,
            metaId: currentRequest.card.id,
            title: currentRequest.card.name,
            season: currentRequest.season,
            episode: currentRequest.episode,
            progressPct: pct,
            action: action
        )
        Task {
            _ = await client.trackersScrobble(input: input)
        }
    }

    // MARK: Floating Overlays (Skip Intro, Up Next, Buffering, Error, Lock)

    private var floatingActionOverlays: some View {
        VStack {
            Spacer()
            HStack {
                Spacer()
                if let skip = controller.activeSkip, !touchLocked, !showingEpisodesOverlay {
                    Button {
                        controller.skipActiveSegment()
                        hapticCount += 1
                    } label: {
                        Label(skip.kind.rawValue, systemImage: "forward.end.fill")
                    }
                    .buttonStyle(PolarPrimaryPillButtonStyle())
                    .padding(.trailing, PolarSpacing.md)
                    .padding(.bottom, showControls ? 112 : 28)
                    .transition(.move(edge: .trailing).combined(with: .opacity))
                } else if let remaining = controller.upNextRemaining,
                          let nextEp = currentRequest.nextEpisode,
                          !touchLocked,
                          !showingEpisodesOverlay {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("UP NEXT · \(remaining)s")
                            .font(.polar(.caption2, weight: .bold))
                            .tracking(0.8)
                            .foregroundStyle(PolarColors.inkSecondary)
                        Text("S\(nextEp.season):E\(nextEp.episode) · \(nextEp.title)")
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        HStack(spacing: 8) {
                            Button("Play Next") {
                                controller.cancelUpNext()
                                autoAdvancedInRow = 0
                                autoAdvance(to: nextEp)
                            }
                            .buttonStyle(PolarPrimaryPillButtonStyle())
                            Button("Cancel") {
                                controller.cancelUpNext()
                            }
                            .buttonStyle(PolarGlassButtonStyle())
                        }
                    }
                    .padding(14)
                    .polarGlass(in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .padding(.trailing, PolarSpacing.md)
                    .padding(.bottom, showControls ? 112 : 28)
                }
            }
        }
    }

    private var bufferingOverlay: some View {
        VStack(spacing: 10) {
            ProgressView()
                .tint(.white)
                .scaleEffect(1.2)
            if !controller.startupStage.isEmpty {
                Text(controller.startupStage)
                    .font(.polar(.caption, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 14)
        .polarGlass(in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }

    private func errorOverlay(_ message: String) -> some View {
        VStack(spacing: 14) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.polar(.largeTitle))
                .foregroundStyle(.orange)
            Text("Playback Problem")
                .font(.polar(.headline))
                .foregroundStyle(PolarColors.ink)
            Text(message)
                .font(.polar(.subheadline))
                .foregroundStyle(PolarColors.inkSecondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 320)
            HStack(spacing: 12) {
                Button("Switch Source") {
                    switchSourceRequest = makeSourceSwitchRequest()
                }
                .buttonStyle(PolarPrimaryPillButtonStyle())
                Button("Close") {
                    controller.close()
                    dismiss()
                }
                .buttonStyle(PolarGlassButtonStyle())
            }
        }
        .padding(22)
        .polarGlass(in: RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    private var touchLockOverlay: some View {
        VStack {
            HStack {
                Spacer()
                Button {
                    touchLocked = false
                    showControls = true
                    scheduleAutoHide()
                } label: {
                    Label("Unlock", systemImage: "lock.fill")
                        .font(.polar(.caption, weight: .semibold))
                }
                .buttonStyle(PolarGlassButtonStyle())
                .padding(PolarSpacing.md)
            }
            Spacer()
        }
    }

    // MARK: Helpers

    private func openPanel(_ next: PlayerPanel) {
        hideTask?.cancel()
        withAnimation(next == .speed ? .spring(duration: 0.38, bounce: 0) : .easeOut(duration: 0.22)) {
            panel = next
            if next == .speed { showControls = true }
        }
    }

    private func closePanel() {
        withAnimation(.easeOut(duration: 0.16)) { panel = nil }
        scheduleAutoHide()
    }

    private func showLevelHud(_ hud: DragHud) {
        dragHudTask?.cancel()
        dragHudHeld = true
        if dragHud == nil {
            withAnimation(.spring(duration: 0.4, bounce: 0.15)) { dragHud = hud }
        } else {
            dragHud = hud
        }
    }

    /// The pill lingers 1.5 s after the finger lifts (`LINGER_MS`).
    private func releaseLevelHud() {
        dragHudHeld = false
        dragHudTask?.cancel()
        dragHudTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(1500))
            guard !Task.isCancelled, !dragHudHeld else { return }
            withAnimation(.easeOut(duration: 0.2)) { dragHud = nil }
        }
    }

    private func scheduleAutoHide() {
        hideTask?.cancel()
        let secs = max(model.settings.controlsHideSecs, 2)
        hideTask = Task {
            try? await Task.sleep(for: .seconds(secs))
            guard !Task.isCancelled, !controller.paused, !isScrubbing, panel == nil else { return }
            withAnimation(.easeOut(duration: 0.25)) {
                showControls = false
            }
        }
    }

    private func toggleMute() {
        if controller.volume > 0 {
            mutedBeforeToggle = controller.volume
            controller.setVolume(0)
        } else {
            controller.setVolume(mutedBeforeToggle ?? 100)
            mutedBeforeToggle = nil
        }
    }

    private func handleExternalAction(_ action: GameControllerMonitor.Action) {
        switch action {
        case .togglePause:
            controller.togglePause()
        case .seekBackward:
            triggerSeek(direction: .back)
        case .seekForward:
            triggerSeek(direction: .forward)
        case .volumeUp:
            controller.setVolume(min(150, controller.volume + 10))
        case .volumeDown:
            controller.setVolume(max(0, controller.volume - 10))
        case .close:
            controller.close()
            dismiss()
        }
    }

    private func makeSourceSwitchRequest() -> SourceSheetRequest {
        SourceSheetRequest(
            card: currentRequest.card,
            videoId: currentRequest.videoId,
            subtitle: currentRequest.subtitle,
            season: currentRequest.season,
            episode: currentRequest.episode,
            episodeTitle: currentRequest.episodeTitle,
            resumeAt: max(0, controller.position),
            episodes: currentRequest.episodes
        )
    }

    private func openEpisodeSources(_ ep: Episode) {
        switchSourceRequest = SourceSheetRequest(
            card: currentRequest.card,
            videoId: ep.id,
            subtitle: "S\(ep.season):E\(ep.episode) · \(ep.title)",
            season: ep.season,
            episode: ep.episode,
            episodeTitle: ep.title,
            resumeAt: 0,
            episodes: currentRequest.episodes,
            isAnime: currentRequest.isAnime
        )
    }

    /// The up-next countdown ran out: the next episode plays. With Auto-Pick on it starts on its best match
    /// straight away; otherwise its sources come up to choose from. After `stillWatchingAfter` episodes in a row
    /// without a touch, it asks first (Settings → Playback → Still Watching).
    private func autoAdvance(to ep: Episode) {
        let limit = model.settings.stillWatchingAfter
        if limit > 0 && autoAdvancedInRow >= limit {
            controller.setPaused(true)
            pendingAdvance = ep
            withAnimation(.easeOut(duration: 0.2)) { askingStillWatching = true }
            return
        }
        autoAdvancedInRow += 1
        guard model.settings.autoPickSource, let client = model.client else {
            openEpisodeSources(ep)
            return
        }
        Task { @MainActor in
            let result = await client.sources(
                kind: currentRequest.card.kind,
                videoId: ep.id,
                device: model.currentDeviceCapabilities(),
                runtimeSec: controller.duration > 0 ? controller.duration : nil,
                connectionMbps: nil
            )
            guard let best = result.sources.first(where: { !$0.source.otherEpisode })?.source else {
                openEpisodeSources(ep)
                return
            }
            let next = PlaybackSessionRequest(
                card: currentRequest.card,
                videoId: ep.id,
                subtitle: "S\(ep.season):E\(ep.episode) · \(ep.title)",
                season: ep.season,
                episode: ep.episode,
                episodeTitle: ep.title,
                source: best,
                resumeAt: 0,
                episodes: currentRequest.episodes,
                isAnime: currentRequest.isAnime
            )
            currentRequest = next
            controller.start(request: next, client: client)
            scrobble(action: .start)
        }
    }

    private var stillWatchingPrompt: some View {
        ZStack {
            Rectangle().fill(.ultraThinMaterial).overlay(Color.black.opacity(0.6)).ignoresSafeArea()
            VStack(spacing: 18) {
                Text("Are you still watching?")
                    .font(.polar(26, weight: .bold))
                    .foregroundStyle(.white)
                Text(currentRequest.card.name)
                    .font(.polar(15))
                    .foregroundStyle(.white.opacity(0.6))
                HStack(spacing: 12) {
                    Button {
                        askingStillWatching = false
                        autoAdvancedInRow = 0
                        if let ep = pendingAdvance {
                            pendingAdvance = nil
                            autoAdvance(to: ep)
                        } else {
                            controller.setPaused(false)
                        }
                    } label: {
                        Text("Continue Watching")
                            .font(.polar(16, weight: .semibold))
                            .foregroundStyle(.black)
                            .padding(.horizontal, 22)
                            .frame(height: 46)
                            .background(Color.white, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    Button {
                        askingStillWatching = false
                        controller.close()
                        dismiss()
                    } label: {
                        Text("Exit")
                            .font(.polar(16, weight: .semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 22)
                            .frame(height: 46)
                            .background(Color.white.opacity(0.16), in: Capsule())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }
}

// MARK: - Animated SkipTransportButton (`src/components/player/SkipTransport.tsx`)

/// Netflix / Polarity skip button: each tap or double-tap rotates the circular arrow and
/// slides the accumulated jump (`-10`, `+20`, `+30`) out to the outer side, folding back after 900ms.
private struct SkipTransportButton: View {
    enum Direction { case back, forward }

    let direction: Direction
    let seconds: Int
    let kick: Int
    let onlyWhenActive: Bool
    let onTap: () -> Void

    @State private var isOut = false
    @State private var totalSeconds = 10
    @State private var arrowAngle: Double = 0
    @State private var totalScale: CGFloat = 1.0
    @State private var foldTask: Task<Void, Never>?

    var body: some View {
        let visible = !onlyWhenActive || isOut
        Button(action: onTap) {
            ZStack {
                Image(systemName: direction == .back ? "gobackward" : "goforward")
                    .font(.polar(38, weight: .ultraLight))
                    .foregroundStyle(.white)
                    .rotationEffect(.degrees(arrowAngle))

                Text("\(seconds)")
                    .font(.polar(13, weight: .bold).monospacedDigit())
                    .foregroundStyle(.white)
                    .opacity(isOut ? 0 : 1)
                    .scaleEffect(isOut ? 0.65 : 1.0)

                Text("\(direction == .back ? "−" : "+")\(totalSeconds)")
                    .font(.polar(17, weight: .bold).monospacedDigit())
                    .foregroundStyle(.white)
                    .scaleEffect(totalScale)
                    .offset(x: isOut ? (direction == .back ? -52 : 52) : 0)
                    .opacity(isOut ? 1 : 0)
            }
            .frame(width: 64, height: 64)
            .contentShape(Circle())
            .opacity(visible ? 1 : 0)
        }
        .buttonStyle(.plain)
        .onChange(of: kick) { oldVal, newVal in
            guard newVal > oldVal else { return }
            let delta = max(1, newVal - oldVal) * seconds
            totalSeconds = isOut ? (totalSeconds + delta) : delta

            withAnimation(.spring(duration: 0.24, bounce: 0.2)) {
                isOut = true
                arrowAngle = direction == .back ? -22 : 22
                totalScale = 1.16
            }
            withAnimation(.easeOut(duration: 0.18).delay(0.11)) {
                arrowAngle = 0
                totalScale = 1.0
            }

            foldTask?.cancel()
            foldTask = Task {
                try? await Task.sleep(for: .milliseconds(900))
                guard !Task.isCancelled else { return }
                withAnimation(.easeOut(duration: 0.22)) {
                    isOut = false
                }
            }
        }
    }
}

// MARK: - Horizontal Netflix/Polarity Episode Rail Overlay (`src/components/player/EpisodeRail.tsx`)

private struct PlayerEpisodeRailOverlay: View {
    let card: Card
    let episodes: [Episode]
    let currentVideoId: String
    /// How far into the episode playing the player is now.
    let currentFraction: Double
    @Bindable var model: AppModel
    let onSelect: (Episode) -> Void
    let onClose: () -> Void

    @State private var selectedSeason: UInt32 = 1
    @State private var progress: [String: Resume] = [:]
    @Environment(\.polarSpoilers) private var spoilers

    private var seasons: [UInt32] {
        var seen = Set<UInt32>()
        var ordered: [UInt32] = []
        for ep in episodes where seen.insert(ep.season).inserted {
            ordered.append(ep.season)
        }
        return ordered
    }

    private var seasonEpisodes: [Episode] {
        episodes.filter { $0.season == selectedSeason }
    }

    var body: some View {
        ZStack {
            Color.black.opacity(0.86)
                .background(.ultraThinMaterial)
                .ignoresSafeArea()

            VStack(alignment: .leading, spacing: 20) {
                // Header: Season dropdown pill top-left, crisp X top-right
                HStack {
                    if seasons.count > 1 {
                        Menu {
                            ForEach(seasons, id: \.self) { season in
                                Button {
                                    selectedSeason = season
                                } label: {
                                    let name = season == 0 ? "Specials" : "Season \(season)"
                                    if season == selectedSeason {
                                        Label(name, systemImage: "checkmark")
                                    } else {
                                        Text(name)
                                    }
                                }
                            }
                        } label: {
                            HStack(spacing: 8) {
                                Text(selectedSeason == 0 ? "Specials" : "Season \(selectedSeason)")
                                    .font(.polar(16, weight: .semibold))
                                Image(systemName: "chevron.down")
                                    .font(.polar(13, weight: .bold))
                            }
                            .foregroundStyle(.white)
                            .padding(.horizontal, 18)
                            .padding(.vertical, 10)
                            .background(Color.white.opacity(0.16), in: Capsule())
                        }
                    } else {
                        Text(selectedSeason == 0 ? "Specials" : "Season \(selectedSeason)")
                            .font(.polar(16, weight: .semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 18)
                            .padding(.vertical, 10)
                            .background(Color.white.opacity(0.16), in: Capsule())
                    }

                    Spacer()

                    Button(action: onClose) {
                        Image(systemName: "xmark")
                            .font(.polar(20, weight: .medium))
                            .foregroundStyle(.white)
                            .frame(width: 40, height: 40)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Close Episodes")
                }
                .padding(.horizontal, 24)
                .padding(.top, 20)

                // Horizontal Episode Rail matching screenshot 4 & EpisodeRail.tsx
                ScrollViewReader { proxy in
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: 16) {
                            ForEach(seasonEpisodes, id: \.id) { ep in
                                let isPlaying = ep.id == currentVideoId
                                episodeRailCard(ep, isPlaying: isPlaying)
                                    .id(ep.id)
                            }
                        }
                        .padding(.horizontal, 24)
                        .padding(.bottom, 24)
                    }
                    .onAppear {
                        if let client = model.client {
                            progress = Dictionary(client.progressFor(metaId: card.id).map { ($0.videoId, $0) }, uniquingKeysWith: { a, _ in a })
                        }
                        if let current = episodes.first(where: { $0.id == currentVideoId }) {
                            selectedSeason = current.season
                        } else if let first = seasons.first {
                            selectedSeason = first
                        }
                        // After the season's cards are laid out (choosing the season above replaces them).
                        DispatchQueue.main.async {
                            proxy.scrollTo(currentVideoId, anchor: .leading)
                        }
                    }
                }

                Spacer(minLength: 0)
            }
        }
    }

    /// A card of the rail (`EpisodeRail.tsx`): the one playing is marked by a small white Playing pill, as
    /// Netflix's is, and keeps its place in the line-up without a ring or a colour of its own.
    private func episodeRailCard(_ ep: Episode, isPlaying: Bool) -> some View {
        let offline = model.downloadForVideo(ep.id)
        let saved = progress[ep.id]
        let state = EpisodeState(ep, progress: saved)
        let fraction = isPlaying ? min(max(currentFraction, 0), 1) : state.fraction
        let hideStill = spoilers.blurStills && !state.watched && !isPlaying
        let meta = episodeMeta(ep, state: state, progress: saved, runtime: nil)
        return VStack(alignment: .leading, spacing: 8) {
            Button {
                if !isPlaying {
                    onSelect(ep)
                }
            } label: {
                ZStack {
                    PolarImage(url: ep.thumbnail ?? card.background, maxPixelSize: 520)
                        .frame(width: 248, height: 140)
                        .blur(radius: hideStill ? 22 : 0)
                        .brightness(hideStill ? -0.3 : 0)
                        .scaleEffect(hideStill ? 1.15 : 1)
                        .frame(width: 248, height: 140)
                        .clipped()

                    if !isPlaying && !state.unreleased {
                        Circle()
                            .fill(Color.black.opacity(0.45))
                            .frame(width: 44, height: 44)
                            .overlay(
                                Image(systemName: "play.fill")
                                    .font(.polar(16))
                                    .foregroundStyle(.white)
                                    .offset(x: 1.5)
                            )
                            .overlay(Circle().strokeBorder(Color.white.opacity(0.85), lineWidth: 1.5))
                    }
                }
                .overlay(alignment: .topLeading) {
                    if isPlaying {
                        Text("Playing")
                            .font(.polar(11, weight: .bold))
                            .foregroundStyle(.black)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(.white, in: Capsule())
                            .padding(8)
                    } else if state.watched {
                        Image(systemName: "checkmark")
                            .font(.polar(11, weight: .heavy))
                            .foregroundStyle(.black)
                            .frame(width: 22, height: 22)
                            .background(.white, in: Circle())
                            .padding(8)
                            .accessibilityLabel("Watched")
                    }
                }
                .overlay(alignment: .bottom) {
                    if fraction > 0 && (isPlaying || !state.watched) {
                        GeometryReader { geo in
                            ZStack(alignment: .leading) {
                                Rectangle().fill(Color.white.opacity(0.3))
                                Rectangle().fill(PolarColors.accent).frame(width: geo.size.width * max(fraction, 0.03))
                            }
                        }
                        .frame(height: 3)
                    }
                }
                .frame(width: 248, height: 140)
                .background(Color.white.opacity(0.06))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .buttonStyle(PosterPressStyle())
            .disabled(state.unreleased && !isPlaying)
            .accessibilityLabel("\(ep.episode). \(ep.title)\(isPlaying ? ", playing" : "")")

            HStack(alignment: .center, spacing: 8) {
                Text("\(ep.episode). \(ep.title.isEmpty ? "Episode \(ep.episode)" : ep.title)")
                    .font(.polar(15, weight: isPlaying ? .bold : .semibold))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Spacer(minLength: 4)
                Image(systemName: offline?.state == .done ? "arrow.down.circle.fill" : "arrow.down.to.line")
                    .font(.polar(16, weight: .medium))
                    .foregroundStyle(offline?.state == .done ? .green : .white.opacity(0.75))
            }

            if !meta.isEmpty && !isPlaying {
                Text(meta)
                    .font(.polar(12.5, weight: .medium).monospacedDigit())
                    .foregroundStyle(.white.opacity(0.55))
            }

            if let overview = ep.overview, !overview.isEmpty, !(spoilers.hideOverviews && !state.watched && !isPlaying) {
                Text(overview)
                    .font(.polar(13))
                    .lineSpacing(2)
                    .foregroundStyle(.white.opacity(0.62))
                    .lineLimit(4)
                    .multilineTextAlignment(.leading)
            }
        }
        .frame(width: 248, alignment: .leading)
    }
}

/// A player control's press: it dims and gives a little under the finger.
struct PlayerActionPressStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduceMotion
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.6 : 1)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.92 : 1)
            .animation(.spring(duration: 0.2, bounce: 0), value: configuration.isPressed)
    }
}
