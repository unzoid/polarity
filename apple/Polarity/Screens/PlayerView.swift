import PolarKit
import SwiftUI
import UIKit

/// Modern Polarity Netflix-styled native video player (`src/screens/Player.tsx`, `SkipTransport.tsx`,
/// `EpisodeRail.tsx`) with borderless transport, animated +/-10 skip counters with directional ripples,
/// hold-to-2x speed, left brightness / right volume swipe HUD, chapter & preview scrubber, horizontal
/// Episode Rail overlay, blurred-glass Sources overlay, Watch Party chat/sync HUD, Stats for Nerds,
/// Sleep Timer, and native tracks/options panels.
struct PlayerView: View {
    let initialRequest: PlaybackSessionRequest
    private let autoResolveRequest: SourceSheetRequest?
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarAccent) private var accentColor
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage("polarity.prefs.animeNo4k") private var animeNo4kPref = false

    @State private var controller = PolarPlayerController()
    @State private var gameController = GameControllerMonitor()
    @State private var currentRequest: PlaybackSessionRequest
    @State private var pendingResolveRequest: SourceSheetRequest?
    @State private var isResolvingSources: Bool
    @State private var resolveStatus: String = "Finding source…"
    @State private var resolveError: String?
    @State private var resolveTask: Task<Void, Never>?
    @State private var playbackLimitTask: Task<Void, Never>?
    @State private var partySwitchTask: Task<Void, Never>?
    @State private var showControls = true
    @State private var mutedBeforeToggle: Double?
    @State private var touchLocked = false
    @State private var showUnlockChip = false
    @State private var lockChipTask: Task<Void, Never>?
    @State private var hideTask: Task<Void, Never>?

    @State private var isScrubbing = false
    @State private var scrubPosition: Double = 0
    @State private var backKick = 0
    @State private var forwardKick = 0
    @State private var rippleSide: SkipTransportButton.Direction?
    @State private var rippleID = 0
    @State private var brightnessLevel: Double = PlayerSceneUtilities.screenBrightness
    @State private var isDraggingBrightnessRail = false
    @State private var dragHud: DragHud?
    @State private var dragHudHeld = false
    @State private var dragHudTask: Task<Void, Never>?
    @State private var dragStartValue: Double?
    @State private var panAxis: PanAxis?
    @State private var isHorizontalSeeking = false
    @State private var showSwipeSeekHud = false
    @State private var swipeSeekOrigin: Double = 0
    @State private var swipeSeekLockDx: CGFloat = 0
    @State private var swipeSeekWasPlaying = false
    @State private var swipeSeekTarget: Double = 0
    @State private var swipeSeekDelta: Double = 0
    @State private var swipeSeekBackward = false
    @State private var swipeSeekAtEdge = false
    @State private var swipeSeekEdgeBumps = 0
    @State private var lastSwipePreviewTime: Double = 0
    @State private var lastSwipePreviewAt: ContinuousClock.Instant = .now
    @State private var swipeSeekFadeTask: Task<Void, Never>?
    @State private var holdingFastSpeed = false
    @GestureState private var isPanGestureActive = false
    @GestureState private var isHoldFastGestureActive = false
    @State private var toastMessage: String?
    @State private var toastTask: Task<Void, Never>?

    @State private var panel: PlayerPanel?
    @State private var showStats = false
    @State private var statsSnapshot: PlayerStatsSnapshot?
    @State private var ephemeralPartyChat: PartyChatInfo?
    @State private var partyToastTask: Task<Void, Never>?
    @State private var lastSeenPartyChatId: String?
    @State private var showingRatingPrompt = false
    @State private var ratedVideoIds: Set<String> = []
    @State private var copiedErrorDetails = false

    /// Episodes played on by themselves since the last touch (Settings → Playback → Still Watching).
    @State private var autoAdvancedInRow = 0
    @State private var askingStillWatching = false
    @State private var pendingAdvance: Episode?
    @State private var hapticCount = 0

    @State private var activeSheet: PlayerSheet?
    @State private var deferredPartyPlayback: PartyPlaybackInfo?
    @State private var switchSourceRequest: SourceSheetRequest?
    @State private var switchSourceIsPartyFollow = false
    @State private var openSettingsAfterSourceDismiss = false

    /// What's open over the video (`OptionsOverlay.tsx`): every picker frosts the picture the same way.
    enum PlayerPanel: Equatable {
        case speed, tracks, options, episodes, party
    }

    private var showingEpisodesOverlay: Bool { panel == .episodes }

    enum PlayerSheet: String, Identifiable {
        case party

        var id: String { rawValue }
    }

    enum PanAxis {
        case brightness, volume, seek
    }

    struct DragHud: Equatable {
        enum Kind { case brightness, volume }
        let kind: Kind
        let fraction: Double
    }

    private static let emptyPlaceholderSource = Source(
        addon: "",
        label: "",
        text: "",
        url: "",
        headers: [],
        otherEpisode: false,
        streamJson: ""
    )

    init(request: PlaybackSessionRequest, model: AppModel) {
        self.initialRequest = request
        self.autoResolveRequest = nil
        self._currentRequest = State(initialValue: request)
        self._isResolvingSources = State(initialValue: false)
        self.model = model
    }

    init(autoRequest: SourceSheetRequest, model: AppModel) {
        let placeholder = PlaybackSessionRequest(
            card: autoRequest.card,
            videoId: autoRequest.videoId,
            subtitle: autoRequest.subtitle,
            season: autoRequest.season,
            episode: autoRequest.episode,
            episodeTitle: autoRequest.episodeTitle,
            source: Self.emptyPlaceholderSource,
            resumeAt: autoRequest.resumeAt,
            episodes: autoRequest.episodes,
            isAnime: autoRequest.isAnime,
            runtimeSec: autoRequest.runtimeSec
        )
        self.initialRequest = placeholder
        self.autoResolveRequest = autoRequest
        self._currentRequest = State(initialValue: placeholder)
        self._isResolvingSources = State(initialValue: true)
        self.model = model
    }

    private var displayedPosition: Double {
        if isHorizontalSeeking { return swipeSeekTarget }
        return isScrubbing ? scrubPosition : controller.position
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
        ZStack {
            Color.black.ignoresSafeArea()

            if !controller.loaded,
               (isResolvingSources || controller.buffering),
               let artURL = currentRequest.card.background ?? currentRequest.card.poster {
                PolarImage(url: artURL, maxPixelSize: 960)
                    .blur(radius: 28)
                    .opacity(0.26)
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
            }

            PolarVideoSurface(surfaceView: controller.videoSurfaceView)
                .ignoresSafeArea()

            if !touchLocked && showControls && (panel == nil || panel == .speed) {
                controlsScrim
                    .transition(.opacity.animation(reduceMotion ? nil : .easeOut(duration: 0.2)))
            }

            GeometryReader { geo in
                let compact = geo.size.width < 460
                ZStack {
                    gestureLayer(size: geo.size)

                    // Directional double-tap seek ripple
                    if let rippleSide, !reduceMotion {
                        DoubleTapRippleOverlay(side: rippleSide, id: rippleID)
                            .allowsHitTesting(false)
                    }

                    if let error = resolveError ?? controller.errorMessage {
                        errorOverlay(error, isResolveError: resolveError != nil)
                            .zIndex(21)
                    } else if (isResolvingSources || controller.buffering) && !isHorizontalSeeking && panel == nil {
                        bufferingOverlay
                            .zIndex(21)
                    }

                    if touchLocked {
                        touchLockOverlay
                    } else if showControls && (panel == nil || panel == .speed) {
                        controlsOverlay(size: geo.size, compact: compact)
                            .transition(.opacity.animation(reduceMotion ? nil : .easeOut(duration: 0.2)))
                    } else if !touchLocked && panel == nil && !isResolvingSources && !controller.buffering && resolveError == nil && controller.errorMessage == nil {
                        // Hidden-controls skip-only layer: double-tap shows just the animated SkipTransport.
                        hiddenSkipLayer(size: geo.size, compact: compact)
                    }

                // Outplayer top-left horizontal thumb-swipe seek card
                if showSwipeSeekHud, panel == nil, !touchLocked {
                    VStack {
                        HStack {
                            OutplayerSeekHud(
                                deltaSeconds: swipeSeekDelta,
                                isBackward: swipeSeekBackward,
                                targetSeconds: swipeSeekTarget,
                                durationSeconds: controller.duration
                            )
                            Spacer(minLength: 0)
                        }
                        .padding(.leading, compact ? 16 : 10)
                        .padding(.top, compact ? 14 : 10)
                        Spacer(minLength: 0)
                    }
                    .allowsHitTesting(false)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.96, anchor: .topLeading)))
                    .zIndex(26)
                }

                watchPartyHudOverlay(compact: compact)
                if panel == nil {
                    floatingActionOverlays
                }

                // Stats for Nerds overlay (top-left)
                if showStats, !showSwipeSeekHud, let stats = statsSnapshot, !touchLocked, panel == nil {
                    VStack {
                        HStack {
                            PlayerStatsHudView(stats: stats) {
                                showStats = false
                            }
                            Spacer()
                        }
                        .padding(.top, showControls ? 64 : 16)
                        .padding(.leading, max(16, geo.safeAreaInsets.leading + 8))
                        Spacer()
                    }
                    .transition(.opacity)
                    .zIndex(22)
                }

                // Hold-to-2x speed pill (top-center)
                if holdingFastSpeed {
                    VStack {
                        HStack(spacing: 6) {
                            Image(systemName: "forward.fill")
                                .font(.polar(12, weight: .bold))
                            Text("2× Speed")
                                .font(.polar(13, weight: .bold).monospacedDigit())
                        }
                        .foregroundStyle(.white)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 7)
                        .background(.ultraThinMaterial, in: Capsule())
                        .overlay(Capsule().strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75))
                        .padding(.top, 18)
                        Spacer()
                    }
                    .allowsHitTesting(false)
                    .transition(.opacity)
                    .zIndex(25)
                }

                // Transient feedback toast (zoom/aspect change, auto-skip notice)
                if let banner = toastMessage ?? controller.lastAutoSkipNotice, panel == nil, !touchLocked {
                    VStack {
                        Text(banner)
                            .font(.polar(13, weight: .semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 14)
                            .padding(.vertical, 8)
                            .background(.ultraThinMaterial, in: Capsule())
                            .overlay(Capsule().strokeBorder(Color.white.opacity(0.18), lineWidth: 0.75))
                            .padding(.top, holdingFastSpeed ? 58 : (showControls ? 64 : 18))
                        Spacer()
                    }
                    .allowsHitTesting(false)
                    .transition(.opacity)
                    .zIndex(24)
                }

                // Solo Netflix ultra-slim brightness / volume bar on edge swipe (when HUD is hidden or for volume).
                if let dragHud, panel == nil, !(dragHud.kind == .brightness && showControls) {
                    let trackH = min(max(geo.size.height * 0.34, 104), 148)
                    HStack {
                        if dragHud.kind == .volume { Spacer() }
                        NetflixVerticalLevelBar(
                            side: dragHud.kind == .brightness ? .left : .right,
                            level: dragHud.fraction,
                            icon: dragHud.kind == .brightness
                                ? "sun.max"
                                : (dragHud.fraction == 0 ? "speaker.slash" : "speaker.wave.2"),
                            trackHeight: trackH
                        )
                        if dragHud.kind == .brightness { Spacer() }
                    }
                    .padding(.horizontal, compact ? 4 : 8)
                    .transition(.opacity)
                    .allowsHitTesting(false)
                }
            }
        }

            // Full-screen overlays live in the root ZStack so their frosted backdrops span 100% edge-to-edge in landscape.
            if showingEpisodesOverlay {
                PlayerEpisodeRailOverlay(
                    card: currentRequest.card,
                    episodes: currentRequest.episodes,
                    currentVideoId: currentRequest.videoId,
                    currentFraction: controller.duration > 0 ? controller.position / controller.duration : 0,
                    isAnime: currentRequest.isAnime,
                    model: model,
                    onSelect: { ep in
                        closePanel()
                        openEpisodeSources(ep)
                    },
                    onDownloadStatus: { message in
                        showToast(message)
                    },
                    onClose: closePanel
                )
                .transition(.opacity.animation(reduceMotion ? nil : .easeOut(duration: 0.2)))
                .zIndex(30)
            }

            switch panel {
            case .speed:
                PlayerSpeedSheet(controller: controller, onClose: closePanel)
                    .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
                    .zIndex(30)
            case .tracks:
                PlayerTracksPanel(controller: controller, model: model, isAnime: currentRequest.isAnime, onClose: closePanel)
                    .transition(.opacity)
                    .zIndex(30)
            case .options:
                PlayerOptionsPanel(
                    controller: controller,
                    showStats: $showStats,
                    onSwitchSource: {
                        closePanel()
                        switchSourceRequest = makeSourceSwitchRequest()
                    },
                    onClose: closePanel
                )
                .transition(.opacity)
                .zIndex(30)
            case .party:
                PlayerWatchPartyPanel(
                    model: model,
                    currentPosition: controller.position,
                    onOpenSettings: {
                        closePanel()
                        hideTask?.cancel()
                        activeSheet = .party
                    },
                    onClose: closePanel
                )
                .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
                .zIndex(30)
            case .episodes, .none:
                EmptyView()
            }
        }
        .statusBarHidden(!showControls)
        .persistentSystemOverlays(.hidden)
        .preferredColorScheme(.dark)
        .onAppear {
            brightnessLevel = PlayerSceneUtilities.screenBrightness
            var prefs = model.settings.playerPreferences(isAnime: currentRequest.isAnime)
            prefs.seekStep = seekStep
            prefs.seekPreviews = model.settings.seekPreviews
            prefs.subtitleDelay = UserDefaults.standard.double(forKey: "polarity.prefs.subtitleDelay")
            controller.preferences = prefs
            controller.tune = PlayerTuneState.loadSaved()
            controller.onRequestNextEpisode = {
                if let nextEp = currentRequest.nextEpisode {
                    autoAdvancedInRow = 0
                    autoAdvance(to: nextEp)
                }
            }
            if let autoReq = autoResolveRequest {
                resolveAndStart(autoReq, preferredBingeGroup: nil, fresh: true)
            } else {
                let viewing = ViewingLimit.active(for: model)
                let isLocalFile = currentRequest.card.id.hasPrefix("local:") && currentRequest.source.url.hasPrefix("file://")
                if viewing.isRestricted && !isLocalFile {
                    isResolvingSources = true
                    resolveStatus = "Checking viewing limit…"
                    let rawCard = currentRequest.card
                    let cardToCheck = rawCard.id.hasPrefix("local:")
                        ? Card(
                            id: "",
                            kind: rawCard.kind,
                            name: rawCard.name,
                            poster: rawCard.poster,
                            background: rawCard.background,
                            logo: rawCard.logo,
                            releaseInfo: rawCard.releaseInfo,
                            rating: rawCard.rating
                        )
                        : rawCard
                    playbackLimitTask?.cancel()
                    playbackLimitTask = Task { @MainActor in
                        let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
                            cardToCheck,
                            limit: viewing,
                            client: model.client,
                            allowNetworkRatings: true
                        )
                        guard !Task.isCancelled else { return }
                        isResolvingSources = false
                        guard allowed else {
                            resolveError = ViewingLimit.notice
                            return
                        }
                        controller.start(request: currentRequest, client: model.client)
                        if model.watchParty.isInParty {
                            model.watchParty.attachPlayer(controller, videoId: currentRequest.videoId)
                            lastSeenPartyChatId = model.watchParty.state?.chat.last?.id
                        }
                        scrobble(action: .start)
                    }
                } else {
                    controller.start(request: currentRequest, client: model.client)
                    if model.watchParty.isInParty {
                        model.watchParty.attachPlayer(controller, videoId: currentRequest.videoId)
                        lastSeenPartyChatId = model.watchParty.state?.chat.last?.id
                    }
                    scrobble(action: .start)
                }
            }
            gameController.onAction = { action in
                handleExternalAction(action)
            }
            gameController.start()
            scheduleAutoHide()
        }
        .onDisappear {
            cancelTransientGestures()
            partySwitchTask?.cancel()
            partySwitchTask = nil
            playbackLimitTask?.cancel()
            resolveTask?.cancel()
            hideTask?.cancel()
            dragHudTask?.cancel()
            swipeSeekFadeTask?.cancel()
            partyToastTask?.cancel()
            toastTask?.cancel()
            lockChipTask?.cancel()
            gameController.onAction = nil
            gameController.stop()
            scrobble(action: .stop)
            model.watchParty.detachPlayer()
            controller.close()
        }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active {
                cancelTransientGestures()
            }
        }
        .onChange(of: isPanGestureActive) { _, isActive in
            if !isActive && (panAxis != nil || isHorizontalSeeking) {
                cancelTransientGestures()
            }
        }
        .onChange(of: isHoldFastGestureActive) { _, isActive in
            if !isActive && holdingFastSpeed {
                holdingFastSpeed = false
                controller.setTemporarySpeed(nil)
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIScreen.brightnessDidChangeNotification)) { _ in
            if !isDraggingBrightnessRail && panAxis != .brightness {
                brightnessLevel = PlayerSceneUtilities.screenBrightness
            }
        }
        .sensoryFeedback(.impact(weight: .light, intensity: 0.6), trigger: swipeSeekEdgeBumps)
        .task(id: showStats) {
            guard showStats else {
                statsSnapshot = nil
                return
            }
            while !Task.isCancelled && showStats {
                statsSnapshot = controller.collectStats()
                try? await Task.sleep(for: .seconds(1))
            }
        }
        .focusable()
        .onKeyPress(.space) {
            if touchLocked { revealUnlockChip(); return .handled }
            controller.togglePause()
            return .handled
        }
        .onKeyPress(.leftArrow) {
            if touchLocked { revealUnlockChip(); return .handled }
            triggerSeek(direction: .back)
            return .handled
        }
        .onKeyPress(.rightArrow) {
            if touchLocked { revealUnlockChip(); return .handled }
            triggerSeek(direction: .forward)
            return .handled
        }
        .onKeyPress(.upArrow) {
            if touchLocked { revealUnlockChip(); return .handled }
            stepVolume(by: 10)
            return .handled
        }
        .onKeyPress(.downArrow) {
            if touchLocked { revealUnlockChip(); return .handled }
            stepVolume(by: -10)
            return .handled
        }
        .onKeyPress(.escape) {
            if touchLocked {
                revealUnlockChip()
            } else if panel != nil {
                closePanel()
            } else {
                controller.close()
                dismiss()
            }
            return .handled
        }
        .onKeyPress(characters: CharacterSet(charactersIn: "mMpPiIsS")) { press in
            if touchLocked { revealUnlockChip(); return .handled }
            let ch = press.characters.lowercased()
            if ch == "m" {
                toggleMute()
                return .handled
            } else if ch == "p" {
                if model.watchParty.isInParty {
                    if panel == .party {
                        closePanel()
                    } else {
                        openPanel(.party)
                    }
                } else {
                    hideTask?.cancel()
                    activeSheet = .party
                }
                return .handled
            } else if ch == "i" {
                showStats.toggle()
                return .handled
            } else if ch == "s", controller.activeSkip != nil {
                controller.skipActiveSegment()
                return .handled
            }
            return .ignored
        }
        .onChange(of: controller.paused) { _, isPaused in
            scrobble(action: isPaused ? .pause : .start)
            if isPaused {
                hideTask?.cancel()
            } else if showControls {
                scheduleAutoHide()
            }
        }
        .onChange(of: controller.ended) { _, didEnd in
            if didEnd {
                scrobble(action: .stop)
                maybeShowPostWatchRating()
            }
        }
        .onChange(of: controller.buffering) { _, isBuffering in
            if !isBuffering && !isResolvingSources && showControls && !controller.paused {
                scheduleAutoHide()
            }
        }
        .onChange(of: controller.activeSource) { _, nextSource in
            if let nextSource, !nextSource.url.isEmpty, nextSource.url != currentRequest.source.url {
                currentRequest = currentRequest.withSource(nextSource)
            }
        }
        .onChange(of: model.watchParty.isInParty) { _, active in
            if active {
                model.watchParty.attachPlayer(controller, videoId: currentRequest.videoId)
                lastSeenPartyChatId = model.watchParty.state?.chat.last?.id
            } else {
                model.watchParty.detachPlayer()
                partyToastTask?.cancel()
                ephemeralPartyChat = nil
                lastSeenPartyChatId = nil
                if panel == .party {
                    panel = nil
                }
            }
        }
        .onChange(of: model.watchParty.state?.chat.last?.id) { _, latestId in
            guard let latestId,
                  latestId != lastSeenPartyChatId,
                  let party = model.watchParty.state,
                  !party.quiet,
                  panel != .party,
                  let msg = party.chat.last
            else {
                lastSeenPartyChatId = latestId
                return
            }
            lastSeenPartyChatId = latestId
            partyToastTask?.cancel()
            if reduceMotion {
                ephemeralPartyChat = msg
            } else {
                withAnimation(.easeOut(duration: 0.2)) { ephemeralPartyChat = msg }
            }
            partyToastTask = Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(4500))
                guard !Task.isCancelled else { return }
                if reduceMotion {
                    ephemeralPartyChat = nil
                } else {
                    withAnimation(.easeOut(duration: 0.25)) { ephemeralPartyChat = nil }
                }
            }
        }
        .onChange(of: controller.upNextRemaining) { _, remaining in
            if remaining == 0, let nextEp = currentRequest.nextEpisode {
                autoAdvance(to: nextEp)
            }
        }
        .onChange(of: controller.speed) { _, speed in
            // Settings → Playback → Remember Playback Speed: the speed picked becomes the default.
            // Never overwrite saved default speed with transient Watch Party PLL drift nudges (`APPLE-20`).
            guard !model.watchParty.isInParty,
                  model.settings.rememberSpeed,
                  abs(model.settings.playbackSpeed - speed) > 0.001 else { return }
            var next = model.settings
            next.playbackSpeed = speed
            model.saveSettings(next)
        }
        .onChange(of: activeSheet) { _, sheet in
            if sheet != nil {
                hideTask?.cancel()
            } else {
                scheduleAutoHide()
            }
        }
        .overlay {
            if askingStillWatching {
                stillWatchingPrompt
                    .transition(.opacity)
                    .zIndex(60)
            } else if controller.sleepTimerEnded {
                sleepEndedOverlay
                    .transition(.opacity)
                    .zIndex(60)
            }
        }
        .sheet(item: $activeSheet, onDismiss: {
            if let pendingParty = deferredPartyPlayback {
                deferredPartyPlayback = nil
                partySwitchTask?.cancel()
                partySwitchTask = Task { @MainActor in
                    await switchToPartyPlayback(pendingParty)
                }
            }
        }) { sheet in
            Group {
                switch sheet {
                case .party:
                    WatchPartySheetView(
                        model: model,
                        currentMedia: currentPartyMedia,
                        currentPosition: controller.position,
                        currentPaused: controller.paused,
                        onSwitchToPartyMedia: { pb in
                            deferredPartyPlayback = pb
                        }
                    )
                }
            }
            .presentationDetents([.medium, .large])
            .presentationDragIndicator(.visible)
            .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .fullScreenCover(item: $switchSourceRequest, onDismiss: {
            if openSettingsAfterSourceDismiss {
                openSettingsAfterSourceDismiss = false
                partySwitchTask?.cancel()
                partySwitchTask = nil
                resolveTask?.cancel()
                controller.close()
                dismiss()
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(350))
                    model.showingSettings = true
                }
            }
        }) { req in
            SourcesOverlayView(
                request: req,
                model: model,
                currentSourceURL: currentRequest.source.url,
                onSelectSource: { chosen in
                    switchSourceRequest = nil
                    let followingParty = switchSourceIsPartyFollow
                    switchSourceIsPartyFollow = false
                    pendingResolveRequest = nil
                    cancelTransientGestures()
                    partySwitchTask?.cancel()
                    partySwitchTask = nil
                    resolveTask?.cancel()
                    resolveTask = nil
                    isResolvingSources = false
                    resolveError = nil
                    let sameVideo = req.videoId == currentRequest.videoId
                    let hadNoSource = currentRequest.source.url.isEmpty
                    if !sameVideo && !hadNoSource {
                        controller.saveProgressNow()
                        scrobble(action: .stop)
                    }
                    let nextReq = PlaybackSessionRequest(
                        card: req.card,
                        videoId: req.videoId,
                        subtitle: req.subtitle,
                        season: req.season,
                        episode: req.episode,
                        episodeTitle: req.episodeTitle,
                        source: chosen,
                        resumeAt: (sameVideo && !hadNoSource) ? max(0, controller.position) : req.resumeAt,
                        episodes: req.episodes.isEmpty ? currentRequest.episodes : req.episodes,
                        isAnime: req.isAnime,
                        runtimeSec: req.runtimeSec ?? currentRequest.runtimeSec
                    )
                    currentRequest = nextReq
                    controller.start(request: nextReq, client: model.client, fresh: !sameVideo || hadNoSource)
                    if !sameVideo || hadNoSource {
                        scrobble(action: .start)
                        if model.watchParty.isInParty {
                            if !sameVideo && !followingParty {
                                model.watchParty.notifyMediaChanged(media: currentPartyMedia, position: 0, paused: false)
                            }
                            model.watchParty.attachPlayer(controller, videoId: nextReq.videoId)
                            lastSeenPartyChatId = model.watchParty.state?.chat.last?.id
                        }
                    }
                },
                onRequestSettings: {
                    openSettingsAfterSourceDismiss = true
                }
            )
        }
    }

    // MARK: Gesture Layer

    /// Single inline clock to the right of the Netflix scrubber (no leading `-` in default remaining mode).
    private var trailingClock: String {
        let remaining = max(0, controller.duration - displayedPosition)
        switch model.settings.timeDisplay {
        case "elapsed", "total":
            return "\(PlaybackTimeFormat.clock(displayedPosition)) / \(PlaybackTimeFormat.clock(controller.duration))"
        case "endsAt":
            guard controller.duration > 0 else { return PlaybackTimeFormat.clock(remaining) }
            let end = Date().addingTimeInterval(remaining / max(controller.effectiveSpeed, 0.1))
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
                guard !touchLocked else {
                    revealUnlockChip()
                    return
                }
                let dir: SkipTransportButton.Direction = location.x < size.width / 2 ? .back : .forward
                triggerSeek(direction: dir, withRipple: true)
            }
            .onTapGesture(count: 1) {
                autoAdvancedInRow = 0
                if touchLocked {
                    revealUnlockChip()
                    return
                }
                if panel == .speed {
                    closePanel()
                    return
                }
                if reduceMotion {
                    showControls.toggle()
                } else {
                    withAnimation(.easeOut(duration: 0.2)) {
                        showControls.toggle()
                    }
                }
                if showControls {
                    scheduleAutoHide()
                } else {
                    hideTask?.cancel()
                }
            }
            .gesture(
                DragGesture(minimumDistance: 14)
                    .updating($isPanGestureActive) { _, state, _ in
                        state = true
                    }
                    .onChanged { value in
                        guard !touchLocked, !holdingFastSpeed, panel == nil else { return }
                        if panAxis == nil {
                            // Exclude system edges (Control Center, home indicator, portrait back-swipe).
                            let start = value.startLocation
                            guard start.y >= 48, start.y <= size.height - 44 else { return }
                            let isPortrait = size.height > size.width
                            if isPortrait && (start.x < 20 || start.x > size.width - 20) { return }

                            let absX = abs(value.translation.width)
                            let absY = abs(value.translation.height)
                            guard hypot(absX, absY) >= 14 else { return }

                            if absX > absY * 1.25 && controller.duration > 0 {
                                panAxis = .seek
                                swipeSeekFadeTask?.cancel()
                                swipeSeekOrigin = controller.position
                                swipeSeekLockDx = value.translation.width
                                swipeSeekWasPlaying = !controller.paused
                                swipeSeekTarget = controller.position
                                swipeSeekDelta = 0
                                swipeSeekBackward = value.translation.width < 0
                                swipeSeekAtEdge = false
                                lastSwipePreviewTime = controller.position
                                lastSwipePreviewAt = .now
                                isHorizontalSeeking = true
                                if swipeSeekWasPlaying {
                                    controller.setPaused(true)
                                }
                                if showControls {
                                    if reduceMotion {
                                        showControls = false
                                    } else {
                                        withAnimation(.easeOut(duration: 0.14)) { showControls = false }
                                    }
                                }
                                if reduceMotion {
                                    showSwipeSeekHud = true
                                } else {
                                    withAnimation(.easeOut(duration: 0.12)) { showSwipeSeekHud = true }
                                }
                                hapticCount += 1
                            } else if absY > absX * 1.25 {
                                if start.x < size.width * 0.45 {
                                    panAxis = .brightness
                                    brightnessLevel = PlayerSceneUtilities.screenBrightness
                                    dragStartValue = brightnessLevel
                                } else if start.x > size.width * 0.55 {
                                    panAxis = .volume
                                    let maxVol = controller.engineKind == .libmpv ? 150.0 : 100.0
                                    dragStartValue = min(controller.volume, maxVol) / maxVol
                                } else {
                                    return
                                }
                            } else {
                                return
                            }
                        }

                        guard let axis = panAxis else { return }
                        switch axis {
                        case .seek:
                            let dx = Double(value.translation.width - swipeSeekLockDx)
                            let absDx = abs(dx)
                            let sign: Double = dx >= 0 ? 1.0 : -1.0
                            let rawDelta: Double
                            if absDx <= 160.0 {
                                rawDelta = dx / 24.0
                            } else {
                                rawDelta = sign * (160.0 / 24.0 + pow((absDx - 160.0) / 140.0, 1.35) * 12.0)
                            }
                            let target = min(max(swipeSeekOrigin + rawDelta, 0), controller.duration)
                            let clampedDelta = target - swipeSeekOrigin
                            let hitEdge = (swipeSeekOrigin + rawDelta) <= 0 || (swipeSeekOrigin + rawDelta) >= controller.duration
                            if hitEdge && !swipeSeekAtEdge {
                                swipeSeekEdgeBumps += 1
                            }
                            swipeSeekAtEdge = hitEdge
                            swipeSeekTarget = target
                            swipeSeekDelta = clampedDelta
                            if clampedDelta < -0.4 {
                                swipeSeekBackward = true
                            } else if clampedDelta > 0.4 {
                                swipeSeekBackward = false
                            }

                            let now = ContinuousClock.now
                            if now - lastSwipePreviewAt >= .milliseconds(180),
                               abs(target - lastSwipePreviewTime) >= 1.0 {
                                lastSwipePreviewAt = now
                                lastSwipePreviewTime = target
                                controller.seekPreview(to: target)
                            }
                        case .brightness:
                            guard let base = dragStartValue else { return }
                            let deltaFraction = Double(-value.translation.height) / max(Double(size.height) * 0.58, 190)
                            let next = min(max(base + deltaFraction, 0.02), 1.0)
                            brightnessLevel = next
                            PlayerSceneUtilities.setScreenBrightness(next)
                            showLevelHud(DragHud(kind: .brightness, fraction: next))
                        case .volume:
                            guard let base = dragStartValue else { return }
                            let deltaFraction = Double(-value.translation.height) / max(Double(size.height) * 0.58, 190)
                            let next = min(max(base + deltaFraction, 0.0), 1.0)
                            let maxVol = controller.engineKind == .libmpv ? 150.0 : 100.0
                            controller.setVolume(next * maxVol)
                            showLevelHud(DragHud(kind: .volume, fraction: next))
                        }
                    }
                    .onEnded { _ in
                        let endedAxis = panAxis
                        panAxis = nil
                        dragStartValue = nil
                        if endedAxis == .seek {
                            let finalTarget = swipeSeekTarget
                            let resumeAfter = swipeSeekWasPlaying
                            isHorizontalSeeking = false
                            swipeSeekAtEdge = false
                            controller.seek(to: finalTarget)
                            if resumeAfter {
                                controller.setPaused(false)
                            }
                            swipeSeekFadeTask?.cancel()
                            swipeSeekFadeTask = Task { @MainActor in
                                try? await Task.sleep(for: .milliseconds(200))
                                guard !Task.isCancelled, !isHorizontalSeeking else { return }
                                if reduceMotion {
                                    showSwipeSeekHud = false
                                } else {
                                    withAnimation(.easeOut(duration: 0.22)) {
                                        showSwipeSeekHud = false
                                    }
                                }
                            }
                        } else if endedAxis != nil {
                            releaseLevelHud()
                        }
                    }
            )
            .simultaneousGesture(
                LongPressGesture(minimumDuration: 0.45, maximumDistance: 14)
                    .sequenced(before: DragGesture(minimumDistance: 0))
                    .updating($isHoldFastGestureActive) { value, state, _ in
                        if case .second(true, _) = value {
                            state = true
                        }
                    }
                    .onChanged { value in
                        guard !touchLocked,
                              panel == nil,
                              !controller.paused,
                              !model.watchParty.isInParty
                        else { return }
                        if case .second(true, _) = value, !holdingFastSpeed {
                            holdingFastSpeed = true
                            controller.setTemporarySpeed(2.0)
                            hapticCount += 1
                            if showControls {
                                showControls = false
                            }
                        }
                    }
                    .onEnded { _ in
                        if holdingFastSpeed {
                            holdingFastSpeed = false
                            controller.setTemporarySpeed(nil)
                        }
                    }
            )
            .simultaneousGesture(
                MagnifyGesture()
                    .onEnded { value in
                        guard !touchLocked, panel == nil else { return }
                        guard value.magnification > 1.08 || value.magnification < 0.92 else { return }
                        let fill = value.magnification > 1.08
                        var next = controller.tune
                        next.zoomFill = fill
                        next.aspectMode = fill ? .fill : .fit
                        controller.applyTune(next)
                        hapticCount += 1
                        showToast(fill ? "Zoom to Fill" : "Fit to Screen")
                    }
            )
            .sensoryFeedback(.impact(flexibility: .soft), trigger: hapticCount)
    }

    private func triggerSeek(direction: SkipTransportButton.Direction, withRipple: Bool = false) {
        let delta = direction == .back ? -Double(seekStep) : Double(seekStep)
        controller.seek(by: delta)
        hapticCount += 1
        if direction == .back {
            backKick += 1
        } else {
            forwardKick += 1
        }
        if withRipple && !reduceMotion {
            rippleSide = direction
            rippleID += 1
        }
        if showControls {
            scheduleAutoHide()
        }
    }

    // MARK: Netflix / Polarity Controls Overlay

    /// Full edge-to-edge HUD vignette scrim extending behind the Dynamic Island, safe areas, and home indicator.
    private var controlsScrim: some View {
        ZStack {
            Color.black.opacity(0.30)
            VStack(spacing: 0) {
                LinearGradient(
                    colors: [Color.black.opacity(0.68), .clear],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 120)

                Spacer(minLength: 0)

                LinearGradient(
                    colors: [.clear, Color.black.opacity(0.78)],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 150)
            }
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }

    private func transportSpacing(for width: CGFloat, compact: Bool) -> CGFloat {
        compact ? max(28, min(width * 0.10, 44)) : max(108, min(width * 0.19, 196))
    }

    private func controlsOverlay(size: CGSize, compact: Bool) -> some View {
        let transportGap = transportSpacing(for: size.width, compact: compact)
        let brightnessTrackH = min(max(size.height * 0.34, 104), 148)
        return ZStack {
            VStack(spacing: 0) {
                // Top Bar: clean borderless X + Title on left; Watch Party, AirPlay, PiP, Rotate, Options, Lock on right
                HStack(spacing: compact ? 0 : 8) {
                    Button {
                        controller.close()
                        dismiss()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.polar(19, weight: .medium))
                            .foregroundStyle(.white)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Close player")
                    .accessibilityIdentifier("player.close")

                    VStack(alignment: .leading, spacing: 1) {
                        Text(formattedHeaderTitle)
                            .font(.polar(compact ? 14.5 : 16, weight: .semibold))
                            .foregroundStyle(.white)
                            .lineLimit(1)
                        if let sleepRem = controller.sleepTimerRemainingSeconds, controller.sleepTimerChoice != .off {
                            Label(PlaybackTimeFormat.clock(Double(sleepRem)), systemImage: "moon.zzz.fill")
                                .font(.polar(11, weight: .semibold).monospacedDigit())
                                .foregroundStyle(.white.opacity(0.82))
                        }
                    }
                    .padding(.leading, 4)

                    Spacer(minLength: 4)

                    Button {
                        if model.watchParty.isInParty {
                            openPanel(.party)
                        } else {
                            hideTask?.cancel()
                            activeSheet = .party
                        }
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
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        } else {
                            Image(systemName: "person.2")
                                .font(.polar(19, weight: .regular))
                                .foregroundStyle(.white)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Watch Party")

                    AirPlayRoutePicker(activeColor: model.settings.resolvedAccentColor)
                        .frame(width: 44, height: 44)

                    if controller.isPiPSupported {
                        Button {
                            controller.togglePictureInPicture()
                        } label: {
                            Image(systemName: controller.isPiPActive ? "pip.exit" : "pip.enter")
                                .font(.polar(19, weight: .regular))
                                .foregroundStyle(.white)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(controller.isPiPActive ? "Exit Picture in Picture" : "Picture in Picture")
                    }

                    if PlayerSceneUtilities.isPhone {
                        let landscape = size.width > size.height
                        Button {
                            PlayerSceneUtilities.requestOrientation(landscape: !landscape)
                            scheduleAutoHide()
                        } label: {
                            Image(systemName: landscape ? "rectangle.portrait.rotate" : "rectangle.landscape.rotate")
                                .font(.polar(17.5, weight: .regular))
                                .foregroundStyle(.white)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(landscape ? "Rotate to Portrait" : "Rotate to Landscape")
                    }

                    Button {
                        openPanel(.options)
                    } label: {
                        Image(systemName: "slider.horizontal.3")
                            .font(.polar(19, weight: .regular))
                            .foregroundStyle(.white)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Options")

                    Button {
                        lockControls()
                    } label: {
                        Image(systemName: "lock.open")
                            .font(.polar(19, weight: .regular))
                            .foregroundStyle(.white)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Lock Controls")
                }
                .padding(.horizontal, compact ? 4 : 8)
                .padding(.top, compact ? 8 : 14)

                Spacer()

                // Center Row: Netflix ultra-slim left brightness slider aligned to X rail + wide 25%/50%/75% transport
                ZStack {
                    if panel == nil {
                        HStack {
                            NetflixVerticalLevelBar(
                                side: .left,
                                level: brightnessLevel,
                                icon: "sun.max",
                                trackHeight: brightnessTrackH,
                                onDrag: { next in
                                    brightnessLevel = next
                                    PlayerSceneUtilities.setScreenBrightness(next)
                                },
                                onDragStateChanged: { dragging in
                                    isDraggingBrightnessRail = dragging
                                    if dragging {
                                        hideTask?.cancel()
                                    } else {
                                        scheduleAutoHide()
                                    }
                                }
                            )
                            Spacer()
                        }
                        .padding(.leading, compact ? 4 : 8)
                    }

                    let centerObstructed = isResolvingSources || resolveError != nil || controller.errorMessage != nil || (controller.buffering && !isHorizontalSeeking)
                    HStack(spacing: transportGap) {
                        SkipTransportButton(
                            direction: .back,
                            seconds: seekStep,
                            kick: backKick,
                            onlyWhenActive: false,
                            compact: compact,
                            kickOffset: compact ? 36 : 48
                        ) {
                            triggerSeek(direction: .back)
                        }

                        Button {
                            controller.togglePause()
                            hapticCount += 1
                            scheduleAutoHide()
                        } label: {
                            Image(systemName: controller.paused ? "play.fill" : "pause.fill")
                                .font(.system(size: compact ? 34 : 38, weight: .regular))
                                .foregroundStyle(.white)
                                .offset(x: controller.paused ? 2 : 0)
                                .shadow(color: .black.opacity(0.45), radius: 6, y: 2)
                                .frame(width: 76, height: 76)
                                .contentShape(Rectangle())
                                .contentTransition(.symbolEffect(.replace))
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(controller.paused ? "Play" : "Pause")
                        .accessibilityIdentifier("player.playpause")

                        SkipTransportButton(
                            direction: .forward,
                            seconds: seekStep,
                            kick: forwardKick,
                            onlyWhenActive: false,
                            compact: compact,
                            kickOffset: compact ? 36 : 48
                        ) {
                            triggerSeek(direction: .forward)
                        }
                    }
                    .opacity(centerObstructed ? 0 : 1)
                    .allowsHitTesting(!centerObstructed)
                }

                Spacer()

                // Bottom Bar: Netflix inline scrubber + centered monochrome action strip
                VStack(spacing: 4) {
                    scrubberRow

                    bottomActionRow
                }
                .opacity(panel == .speed ? 0 : 1)
                .allowsHitTesting(panel != .speed)
                .padding(.horizontal, compact ? 16 : 20)
                .padding(.bottom, compact ? 8 : 10)
            }
        }
    }

    private func hiddenSkipLayer(size: CGSize, compact: Bool) -> some View {
        let transportGap = transportSpacing(for: size.width, compact: compact)
        return HStack(spacing: 76 + transportGap * 2) {
            SkipTransportButton(
                direction: .back,
                seconds: seekStep,
                kick: backKick,
                onlyWhenActive: true,
                compact: compact,
                kickOffset: compact ? 36 : 48
            ) {
                triggerSeek(direction: .back)
            }

            SkipTransportButton(
                direction: .forward,
                seconds: seekStep,
                kick: forwardKick,
                onlyWhenActive: true,
                compact: compact,
                kickOffset: compact ? 36 : 48
            ) {
                triggerSeek(direction: .forward)
            }
        }
        .allowsHitTesting(false)
    }

    // MARK: Sleek Scrubber with Buffered Range, Chapters, Segments & Preview Thumbnails

    private var scrubberRow: some View {
        PlayerScrubber(
            position: min(max(displayedPosition, 0), max(controller.duration, 0)),
            duration: controller.duration,
            buffered: controller.bufferedPosition,
            segments: controller.mergedSkipSegments ?? controller.skipSegments,
            chapters: controller.chapters,
            seekPreviews: controller.seekPreviews,
            showPreviews: model.settings.seekPreviews,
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
            },
            onCancel: {
                isScrubbing = false
                scheduleAutoHide()
            }
        )
    }

    // MARK: Clean Borderless Bottom Action Strip (Netflix / Polarity style)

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
            hideTask?.cancel()
            switchSourceRequest = makeSourceSwitchRequest()
        })
        if let nextEp = currentRequest.nextEpisode {
            list.append(BottomAction(id: "next", icon: "forward.end", title: "Next Episode", short: "Next") { openEpisodeSources(nextEp) })
        }
        return list
    }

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
            HStack(spacing: 8) {
                Image(systemName: action.icon)
                    .font(.polar(18.5, weight: .regular))
                Text(title)
                    .font(.polar(14, weight: action.active ? .bold : .semibold))
                    .contentTransition(.numericText())
            }
            .foregroundStyle(action.active ? .white : .white.opacity(0.92))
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
                    .font(.polar(18.5, weight: .regular))
                    .frame(height: 22)
                Text(action.short)
                    .font(.polar(11, weight: action.active ? .bold : .semibold))
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                    .contentTransition(.numericText())
            }
            .foregroundStyle(action.active ? .white : .white.opacity(0.92))
            .frame(maxWidth: .infinity, minHeight: 48)
            .contentShape(Rectangle())
        }
        .buttonStyle(PlayerActionPressStyle())
        .accessibilityLabel(action.title)
    }

    // MARK: Watch Party Chat, Reactions & Sync HUD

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
    private func watchPartyHudOverlay(compact: Bool) -> some View {
        if let party = model.watchParty.state, !touchLocked, !showingEpisodesOverlay, panel == nil {
            VStack(alignment: .trailing, spacing: 6) {
                HStack(alignment: .top) {
                    Spacer(minLength: 0)

                    // Ephemeral Watch Party status, reactions, and brief chat toasts cleanly tucked top-right
                    // (zero collision with the left brightness rail or center transport).
                    VStack(alignment: .trailing, spacing: 6) {
                        if let pb = party.playback, pb.held {
                            Label("Waiting for everyone…", systemImage: "hourglass")
                                .font(.polar(12, weight: .semibold))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 11)
                                .padding(.vertical, 6)
                                .polarGlass(in: Capsule(), onArtwork: true)
                                .allowsHitTesting(false)
                        }

                        if let me = party.members.first(where: \.isMe), let behind = me.behindSeconds, behind > 0 {
                            Button {
                                model.watchParty.syncNow()
                                hapticCount += 1
                            } label: {
                                Label("\(behind)s behind · Sync", systemImage: "arrow.triangle.2.circlepath")
                                    .font(.polar(12, weight: .semibold))
                                    .foregroundStyle(.white)
                            }
                            .buttonStyle(PolarGlassButtonStyle())
                        }

                        if !party.quiet {
                            if !party.reactions.isEmpty {
                                VStack(alignment: .trailing, spacing: 4) {
                                    ForEach(party.reactions.suffix(3), id: \.id) { r in
                                        HStack(spacing: 5) {
                                            Text(r.emoji)
                                                .font(.polar(17))
                                            if let who = r.authorName {
                                                Text(who)
                                                    .font(.polar(11.5, weight: .semibold))
                                                    .foregroundStyle(.white.opacity(0.88))
                                                    .lineLimit(1)
                                            }
                                        }
                                        .padding(.horizontal, 9)
                                        .padding(.vertical, 4)
                                        .polarGlass(in: Capsule(), onArtwork: true)
                                    }
                                }
                                .allowsHitTesting(false)
                            }

                            if let toast = ephemeralPartyChat {
                                HStack(spacing: 6) {
                                    Text(toast.authorName)
                                        .font(.polar(11.5, weight: .bold))
                                        .foregroundStyle(.white.opacity(0.78))
                                    Text(toast.text)
                                        .font(.polar(12, weight: .medium))
                                        .foregroundStyle(.white)
                                        .lineLimit(2)
                                }
                                .padding(.horizontal, 11)
                                .padding(.vertical, 6)
                                .frame(maxWidth: 230, alignment: .trailing)
                                .polarGlass(in: RoundedRectangle(cornerRadius: 12, style: .continuous), onArtwork: true)
                                .transition(.opacity)
                                .allowsHitTesting(false)
                            }

                            if let note = party.notes.last {
                                Text(note.system ? note.text : "\(note.authorName ?? "Someone") \(note.text)")
                                    .font(.polar(11.5, weight: .medium))
                                    .foregroundStyle(.white.opacity(0.88))
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 5)
                                    .polarGlass(in: Capsule(), onArtwork: true)
                                    .allowsHitTesting(false)
                            }
                        }
                    }
                }
                .padding(.top, showControls ? (compact ? 58 : 66) : 14)
                .padding(.trailing, compact ? 12 : 16)

                Spacer(minLength: 0)
            }
        }
    }

    private func scrobble(action: ScrobbleEventKind) {
        let autoScrobble = UserDefaults.standard.object(forKey: "polarity.prefs.autoScrobble") as? Bool ?? true
        guard autoScrobble else { return }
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

    // MARK: Floating Overlays (Skip Intro/Recap/Credits, Sleep Warning, Up Next, Buffering, Error, Lock)

    private var floatingActionOverlays: some View {
        VStack {
            Spacer()
            HStack {
                Spacer()
                VStack(alignment: .trailing, spacing: 10) {
                    // Sleep timer final-minute warning
                    if let rem = controller.sleepTimerRemainingSeconds,
                       controller.sleepTimerChoice != .off,
                       rem > 0, rem <= 60,
                       !touchLocked, !showingEpisodesOverlay {
                        HStack(spacing: 10) {
                            Label("Sleeping in \(rem)s", systemImage: "moon.zzz.fill")
                                .font(.polar(13, weight: .semibold).monospacedDigit())
                                .foregroundStyle(.white)
                            Button("+15m") {
                                controller.extendSleepTimer()
                            }
                            .font(.polar(12.5, weight: .bold))
                            .foregroundStyle(.black)
                            .padding(.horizontal, 10)
                            .frame(minHeight: 32)
                            .background(Color.white, in: Capsule())
                            .buttonStyle(.plain)

                            Button("Cancel") {
                                controller.cancelSleepTimer()
                            }
                            .font(.polar(12.5, weight: .semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 10)
                            .frame(minHeight: 32)
                            .background(Color.white.opacity(0.18), in: Capsule())
                            .buttonStyle(.plain)
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)
                        .polarGlass(in: Capsule())
                    }

                    if showingRatingPrompt, !touchLocked, !showingEpisodesOverlay {
                        ratingPromptCard
                            .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
                    } else if let skip = controller.activeSkip, !touchLocked, !showingEpisodesOverlay {
                        Button {
                            controller.skipActiveSegment()
                            hapticCount += 1
                        } label: {
                            Label(skip.kind.rawValue, systemImage: "forward.end.fill")
                        }
                        .buttonStyle(PolarPrimaryPillButtonStyle())
                        .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
                    } else if let remaining = controller.upNextRemaining,
                              let nextEp = currentRequest.nextEpisode,
                              !touchLocked,
                              !showingEpisodesOverlay {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("UP NEXT · \(remaining)s")
                                .font(.polar(.caption2, weight: .bold).monospacedDigit())
                                .tracking(0.8)
                                .foregroundStyle(.white.opacity(0.7))
                            Text("S\(nextEp.season):E\(nextEp.episode) · \(nextEp.title)")
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(.white)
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
                    }
                }
                .padding(.trailing, PolarSpacing.md)
                .padding(.bottom, showControls ? 118 : 28)
            }
        }
    }

    private var ratingPromptCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("Rate \(currentRequest.card.name)", systemImage: "star.fill")
                    .font(.polar(14, weight: .semibold))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Spacer(minLength: 8)
                Button {
                    showingRatingPrompt = false
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(13, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.75))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(-10)
                .accessibilityLabel("Dismiss rating prompt")
            }

            HStack(spacing: 4) {
                ForEach(1...10, id: \.self) { score in
                    Button {
                        submitPostWatchRating(UInt8(score))
                    } label: {
                        Text("\(score)")
                            .font(.polar(13, weight: .bold).monospacedDigit())
                            .foregroundStyle(.white)
                            .frame(width: 28, height: 32)
                            .background(Color.white.opacity(0.14), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Rate \(score) out of 10")
                }
            }
        }
        .padding(14)
        .polarGlass(in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }

    private func maybeShowPostWatchRating() {
        let askRating = UserDefaults.standard.bool(forKey: "polarity.prefs.askRating")
        guard askRating,
              model.trackers.contains(where: \.linked),
              !currentRequest.card.id.hasPrefix("local:"),
              !ratedVideoIds.contains(currentRequest.videoId)
        else { return }
        ratedVideoIds.insert(currentRequest.videoId)
        if reduceMotion {
            showingRatingPrompt = true
        } else {
            withAnimation(.easeOut(duration: 0.22)) { showingRatingPrompt = true }
        }
    }

    private func submitPostWatchRating(_ score: UInt8) {
        showingRatingPrompt = false
        hapticCount += 1
        guard let client = model.client else { return }
        let kind = currentRequest.card.kind
        let metaId = currentRequest.card.id
        Task { @MainActor in
            let count = await client.trackersRate(kind: kind, metaId: metaId, score10: score)
            if count > 0 {
                showToast("Rated \(score)/10")
            }
        }
    }

    private var bufferingOverlay: some View {
        let statusText: String? = isResolvingSources ? resolveStatus : controller.failoverStatus
        return VStack(spacing: 10) {
            ProgressView()
                .progressViewStyle(.circular)
                .tint(.white)
                .scaleEffect(1.3)
                .frame(width: 56, height: 56)
                .background(Color.black.opacity(0.36), in: Circle())
                .shadow(color: .black.opacity(0.45), radius: 8, y: 2)

            if let statusText, !statusText.isEmpty {
                Text(statusText)
                    .font(.polar(13, weight: .medium))
                    .foregroundStyle(.white.opacity(0.78))
                    .shadow(color: .black.opacity(0.6), radius: 4, y: 1)
            }
        }
        .allowsHitTesting(false)
        .accessibilityLabel(statusText ?? "Loading video")
    }

    private func errorOverlay(_ message: String, isResolveError: Bool = false) -> some View {
        VStack(spacing: 14) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.polar(.largeTitle))
                .foregroundStyle(.orange)
            Text("Playback Problem")
                .font(.polar(.headline))
                .foregroundStyle(.white)
            Text(message)
                .font(.polar(.subheadline))
                .foregroundStyle(.white.opacity(0.75))
                .multilineTextAlignment(.center)
                .frame(maxWidth: 320)

            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) {
                    errorActionButtons(isResolveError: isResolveError)
                }
                VStack(spacing: 10) {
                    errorActionButtons(isResolveError: isResolveError)
                }
            }

            if !isResolveError {
                Button {
                    UIPasteboard.general.string = controller.redactedErrorReport()
                    copiedErrorDetails = true
                    Task { @MainActor in
                        try? await Task.sleep(for: .seconds(2))
                        copiedErrorDetails = false
                    }
                } label: {
                    Label(copiedErrorDetails ? "Copied Details" : "Copy Details", systemImage: copiedErrorDetails ? "checkmark" : "doc.on.doc")
                        .font(.polar(12.5, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.75))
                        .frame(minHeight: 36)
                }
                .buttonStyle(.plain)
            }
        }
        .padding(22)
        .polarGlass(in: RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    @ViewBuilder
    private func errorActionButtons(isResolveError: Bool) -> some View {
        Button(isResolveError ? "Try Again" : "Retry") {
            if isResolveError {
                let req = pendingResolveRequest ?? makeSourceSwitchRequest(autoStart: true)
                resolveAndStart(req, preferredBingeGroup: nil, fresh: true)
            } else {
                controller.retryCurrentSource()
            }
        }
        .buttonStyle(PolarPrimaryPillButtonStyle())
        Button(isResolveError ? "Choose Source" : "Switch Source") {
            if isResolveError, let pending = pendingResolveRequest {
                switchSourceRequest = SourceSheetRequest(
                    card: pending.card,
                    videoId: pending.videoId,
                    subtitle: pending.subtitle,
                    season: pending.season,
                    episode: pending.episode,
                    episodeTitle: pending.episodeTitle,
                    resumeAt: max(pending.resumeAt, model.progressForVideo(metaId: pending.card.id, videoId: pending.videoId)),
                    runtimeSec: pending.runtimeSec,
                    episodes: pending.episodes.isEmpty ? currentRequest.episodes : pending.episodes,
                    isAnime: pending.isAnime,
                    autoStart: false
                )
            } else {
                switchSourceRequest = makeSourceSwitchRequest()
            }
        }
        .buttonStyle(PolarGlassButtonStyle())
        Button("Close") {
            resolveTask?.cancel()
            controller.close()
            dismiss()
        }
        .buttonStyle(PolarGlassButtonStyle())
    }

    /// Clean locked screen (`TouchLock.tsx`): video stays unobstructed; a tap reveals Unlock for 3 seconds.
    private var touchLockOverlay: some View {
        ZStack {
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture {
                    revealUnlockChip()
                }

            if showUnlockChip {
                VStack {
                    HStack {
                        Spacer()
                        Button {
                            lockChipTask?.cancel()
                            touchLocked = false
                            showUnlockChip = false
                            showControls = true
                            scheduleAutoHide()
                        } label: {
                            Label("Unlock", systemImage: "lock.fill")
                                .font(.polar(14, weight: .semibold))
                        }
                        .buttonStyle(PolarGlassButtonStyle())
                        .padding(PolarSpacing.md)
                        .accessibilityLabel("Unlock player controls")
                    }
                    Spacer()
                }
                .transition(.opacity)
            }
        }
        .accessibilityLabel("Screen locked")
    }

    private var sleepEndedOverlay: some View {
        ZStack {
            Rectangle().fill(.ultraThinMaterial).overlay(Color.black.opacity(0.82)).ignoresSafeArea()
            VStack(spacing: 18) {
                Image(systemName: "moon.zzz.fill")
                    .font(.polar(36))
                    .foregroundStyle(.white.opacity(0.9))
                Text("Sleep Timer Ended")
                    .font(.polar(24, weight: .bold))
                    .foregroundStyle(.white)
                Text(currentRequest.card.name)
                    .font(.polar(15))
                    .foregroundStyle(.white.opacity(0.65))
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 12) { sleepEndedButtons }
                    VStack(spacing: 10) { sleepEndedButtons }
                }
            }
            .padding(24)
        }
    }

    @ViewBuilder
    private var sleepEndedButtons: some View {
        Button {
            controller.dismissSleepTimerEnded(resume: true)
        } label: {
            Text("Resume Watching")
                .font(.polar(16, weight: .semibold))
                .foregroundStyle(.black)
                .padding(.horizontal, 22)
                .frame(height: 46)
                .background(Color.white, in: Capsule())
        }
        .buttonStyle(.plain)

        Button {
            controller.dismissSleepTimerEnded(resume: false)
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

    // MARK: Helpers

    private func lockControls() {
        hideTask?.cancel()
        touchLocked = true
        showControls = false
        revealUnlockChip()
    }

    private func revealUnlockChip() {
        lockChipTask?.cancel()
        if reduceMotion {
            showUnlockChip = true
        } else {
            withAnimation(.easeOut(duration: 0.18)) { showUnlockChip = true }
        }
        lockChipTask = Task { @MainActor in
            try? await Task.sleep(for: .seconds(3))
            guard !Task.isCancelled else { return }
            if reduceMotion {
                showUnlockChip = false
            } else {
                withAnimation(.easeOut(duration: 0.25)) { showUnlockChip = false }
            }
        }
    }

    private func showToast(_ text: String) {
        toastTask?.cancel()
        if reduceMotion {
            toastMessage = text
        } else {
            withAnimation(.easeOut(duration: 0.16)) { toastMessage = text }
        }
        toastTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(1600))
            guard !Task.isCancelled else { return }
            if reduceMotion {
                toastMessage = nil
            } else {
                withAnimation(.easeOut(duration: 0.2)) { toastMessage = nil }
            }
        }
    }

    private func openPanel(_ next: PlayerPanel) {
        hideTask?.cancel()
        if next == .party {
            partyToastTask?.cancel()
            ephemeralPartyChat = nil
        }
        if reduceMotion {
            panel = next
            if next == .speed { showControls = true }
        } else {
            withAnimation(next == .speed ? .spring(duration: 0.38, bounce: 0) : .easeOut(duration: 0.22)) {
                panel = next
                if next == .speed { showControls = true }
            }
        }
    }

    private func closePanel() {
        if reduceMotion {
            panel = nil
        } else {
            withAnimation(.easeOut(duration: 0.16)) { panel = nil }
        }
        scheduleAutoHide()
    }

    private func showLevelHud(_ hud: DragHud) {
        dragHudTask?.cancel()
        dragHudHeld = true
        if dragHud == nil && !reduceMotion {
            withAnimation(.spring(duration: 0.4, bounce: 0.15)) { dragHud = hud }
        } else {
            dragHud = hud
        }
    }

    /// The slim level bar lingers 1.0 s after the finger lifts, then fades over 220ms.
    private func releaseLevelHud() {
        dragHudHeld = false
        dragHudTask?.cancel()
        dragHudTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(1000))
            guard !Task.isCancelled, !dragHudHeld else { return }
            if reduceMotion {
                dragHud = nil
            } else {
                withAnimation(.easeOut(duration: 0.22)) { dragHud = nil }
            }
        }
    }

    private func scheduleAutoHide() {
        hideTask?.cancel()
        let secs = max(model.settings.controlsHideSecs, 2)
        hideTask = Task {
            try? await Task.sleep(for: .seconds(secs))
            guard !Task.isCancelled,
                  !controller.paused,
                  !isResolvingSources,
                  resolveError == nil,
                  controller.errorMessage == nil,
                  !(controller.buffering && controller.duration <= 0),
                  !isScrubbing,
                  !isDraggingBrightnessRail,
                  !isHorizontalSeeking,
                  panel == nil,
                  activeSheet == nil,
                  switchSourceRequest == nil,
                  !askingStillWatching
            else { return }
            if reduceMotion {
                showControls = false
            } else {
                withAnimation(.easeOut(duration: 0.25)) {
                    showControls = false
                }
            }
        }
    }

    private func stepVolume(by delta: Double) {
        let maxVol = controller.engineKind == .libmpv ? 150.0 : 100.0
        let next = min(maxVol, max(0, controller.volume + delta))
        controller.setVolume(next)
        showLevelHud(DragHud(kind: .volume, fraction: next / maxVol))
        releaseLevelHud()
    }

    private func toggleMute() {
        if controller.volume > 0 {
            mutedBeforeToggle = controller.volume
            controller.setVolume(0)
            showLevelHud(DragHud(kind: .volume, fraction: 0))
            releaseLevelHud()
        } else {
            let restored = mutedBeforeToggle ?? 100
            controller.setVolume(restored)
            mutedBeforeToggle = nil
            let maxVol = controller.engineKind == .libmpv ? 150.0 : 100.0
            showLevelHud(DragHud(kind: .volume, fraction: min(1, restored / maxVol)))
            releaseLevelHud()
        }
    }

    private func handleExternalAction(_ action: GameControllerMonitor.Action) {
        if touchLocked {
            revealUnlockChip()
            return
        }
        switch action {
        case .togglePause:
            controller.togglePause()
        case .seekBackward:
            triggerSeek(direction: .back)
        case .seekForward:
            triggerSeek(direction: .forward)
        case .volumeUp:
            stepVolume(by: 10)
        case .volumeDown:
            stepVolume(by: -10)
        case .close:
            if panel != nil {
                closePanel()
            } else {
                controller.close()
                dismiss()
            }
        }
    }

    private func makeSourceSwitchRequest(autoStart: Bool = false) -> SourceSheetRequest {
        SourceSheetRequest(
            card: currentRequest.card,
            videoId: currentRequest.videoId,
            subtitle: currentRequest.subtitle,
            season: currentRequest.season,
            episode: currentRequest.episode,
            episodeTitle: currentRequest.episodeTitle,
            resumeAt: max(0, controller.position > 0 ? controller.position : currentRequest.resumeAt),
            runtimeSec: currentRequest.runtimeSec ?? (controller.duration > 0 ? controller.duration : nil),
            episodes: currentRequest.episodes,
            isAnime: currentRequest.isAnime,
            autoStart: autoStart
        )
    }

    private func cancelTransientGestures() {
        if holdingFastSpeed {
            holdingFastSpeed = false
            controller.setTemporarySpeed(nil)
        }
        let endedAxis = panAxis
        panAxis = nil
        dragStartValue = nil
        if endedAxis == .seek || isHorizontalSeeking {
            let resumeAfter = swipeSeekWasPlaying
            swipeSeekWasPlaying = false
            isHorizontalSeeking = false
            swipeSeekAtEdge = false
            swipeSeekFadeTask?.cancel()
            showSwipeSeekHud = false
            if resumeAfter && scenePhase == .active {
                controller.setPaused(false)
            }
        } else if endedAxis != nil {
            releaseLevelHud()
        }
        if isScrubbing {
            isScrubbing = false
            scheduleAutoHide()
        }
        if isDraggingBrightnessRail {
            isDraggingBrightnessRail = false
            releaseLevelHud()
        }
    }

    private func openEpisodeSources(_ ep: Episode) {
        hideTask?.cancel()
        switchSourceIsPartyFollow = false
        let savedResume = model.progressForVideo(metaId: currentRequest.card.id, videoId: ep.id)
        switchSourceRequest = SourceSheetRequest(
            card: currentRequest.card,
            videoId: ep.id,
            subtitle: "S\(ep.season):E\(ep.episode) · \(ep.title)",
            season: ep.season,
            episode: ep.episode,
            episodeTitle: ep.title,
            resumeAt: savedResume,
            runtimeSec: controller.duration > 0 ? controller.duration : currentRequest.runtimeSec,
            episodes: currentRequest.episodes,
            isAnime: currentRequest.isAnime,
            autoStart: false
        )
    }

    /// Transitions the existing `PlayerView` in-place to the Watch Party room's active stream (`APPLE-8`)
    /// so tapping "Watch Current Stream" inside the player never stacks a second live player.
    private func switchToPartyPlayback(_ pb: PartyPlaybackInfo) async {
        guard !Task.isCancelled else { return }
        cancelTransientGestures()
        resolveTask?.cancel()
        resolveTask = nil
        controller.cancelUpNext()
        if !currentRequest.source.url.isEmpty {
            controller.saveProgressNow()
            scrobble(action: .stop)
        }
        controller.setPaused(true)

        let media = pb.media
        if let directURL = media.url?.trimmingCharacters(in: .whitespacesAndNewlines), !directURL.isEmpty {
            let checked = checkPartyLink(input: directURL)
            guard checked.ok else {
                resolveError = checked.urlOrReason
                partySwitchTask = nil
                return
            }
            let name = media.label ?? media.videoId
            let viewing = ViewingLimit.active(for: model)
            if viewing.isRestricted {
                isResolvingSources = true
                resolveStatus = "Checking viewing limit…"
                let probeCard = Card(
                    id: media.metaId.hasPrefix("local:") ? "" : media.metaId,
                    kind: media.kind,
                    name: name,
                    poster: nil,
                    background: nil,
                    logo: nil,
                    releaseInfo: nil,
                    rating: nil
                )
                let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
                    probeCard,
                    limit: viewing,
                    client: model.client,
                    allowNetworkRatings: true
                )
                guard !Task.isCancelled else { return }
                guard allowed else {
                    isResolvingSources = false
                    pendingResolveRequest = nil
                    resolveError = ViewingLimit.notice
                    partySwitchTask = nil
                    return
                }
            }
            guard !Task.isCancelled else { return }
            let card = Card(
                id: media.metaId,
                kind: media.kind,
                name: name,
                poster: nil,
                background: nil,
                logo: nil,
                releaseInfo: nil,
                rating: nil
            )
            let source = Source(
                addon: "Watch Party",
                label: "Shared Link",
                text: name,
                url: checked.urlOrReason,
                headers: [],
                otherEpisode: false,
                streamJson: "{}"
            )
            let nextReq = PlaybackSessionRequest(
                card: card,
                videoId: media.videoId,
                subtitle: media.label,
                source: source,
                resumeAt: pb.expectedPosition
            )
            pendingResolveRequest = nil
            resolveError = nil
            isResolvingSources = false
            partySwitchTask = nil
            currentRequest = nextReq
            controller.start(request: nextReq, client: model.client, fresh: true)
            attachWatchPartyIfNeeded(videoId: nextReq.videoId, notifyChanged: false)
            scrobble(action: .start)
            return
        }

        let parts = media.videoId.split(separator: ":")
        var season: UInt32? = parts.count >= 3 ? UInt32(parts[parts.count - 2]) : nil
        var episode: UInt32? = parts.count >= 3 ? UInt32(parts[parts.count - 1]) : nil
        var card = Card(
            id: media.metaId,
            kind: media.kind,
            name: media.label ?? media.metaId,
            poster: nil,
            background: nil,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
        var episodes: [Episode] = []
        var episodeTitle: String?
        if let client = model.client,
           let detail = try? await client.meta(kind: media.kind, id: media.metaId) {
            card = detail.card
            episodes = detail.episodes
            if let matchedEp = episodes.first(where: { $0.id == media.videoId }) {
                episodeTitle = matchedEp.title
                season = season ?? matchedEp.season
                episode = episode ?? matchedEp.episode
            }
        }
        guard !Task.isCancelled else { return }

        let targetReq = SourceSheetRequest(
            card: card,
            videoId: media.videoId,
            subtitle: media.label,
            season: season,
            episode: episode,
            episodeTitle: episodeTitle,
            resumeAt: pb.expectedPosition,
            episodes: episodes,
            autoStart: model.settings.autoPickSource
        )
        partySwitchTask = nil
        if model.settings.autoPickSource {
            resolveAndStart(
                targetReq,
                preferredBingeGroup: nil,
                fresh: true,
                notifyPartyMediaChange: false,
                cancelPartySwitch: false
            )
        } else {
            switchSourceIsPartyFollow = true
            switchSourceRequest = targetReq
        }
    }

    /// Resolves sources directly inside `PlayerView` (no flashing `SourcesOverlayView`), prioritizing:
    /// 1. Completed offline download (`.done`)
    /// 2. Saved stream on Resume (`savedSource.ts`)
    /// 3. Matching `bingeGroup` on Up Next
    /// 4. Ranked filtered Best Match candidates with automatic cross-addon failover in `PolarPlayerController`.
    private func resolveAndStart(
        _ req: SourceSheetRequest,
        preferredBingeGroup: String?,
        fresh: Bool,
        notifyPartyMediaChange: Bool = true,
        cancelPartySwitch: Bool = true
    ) {
        cancelTransientGestures()
        if cancelPartySwitch {
            partySwitchTask?.cancel()
            partySwitchTask = nil
        }
        resolveTask?.cancel()
        controller.cancelUpNext()
        controller.setPaused(true)
        pendingResolveRequest = req
        resolveError = nil
        isResolvingSources = true
        resolveStatus = "Finding source…"
        showControls = true
        hideTask?.cancel()

        let viewing = ViewingLimit.active(for: model)

        // 1. Completed offline download plays directly with zero network wait (unless blocked by viewing limit).
        if !viewing.isRestricted, let offline = model.downloadForVideo(req.videoId), offline.state == .done {
            let localReq = offline.asPlaybackRequest(resumeAt: req.resumeAt)
            let playback = PlaybackSessionRequest(
                card: req.card,
                videoId: req.videoId,
                subtitle: req.subtitle ?? localReq.subtitle,
                season: req.season ?? localReq.season,
                episode: req.episode ?? localReq.episode,
                episodeTitle: req.episodeTitle ?? localReq.episodeTitle,
                source: localReq.source,
                resumeAt: req.resumeAt,
                episodes: req.episodes.isEmpty ? currentRequest.episodes : req.episodes,
                isAnime: req.isAnime,
                runtimeSec: req.runtimeSec
            )
            pendingResolveRequest = nil
            currentRequest = playback
            isResolvingSources = false
            controller.start(request: playback, client: model.client, fresh: fresh)
            attachWatchPartyIfNeeded(
                videoId: playback.videoId,
                notifyChanged: notifyPartyMediaChange && (!fresh || playback.videoId != initialRequest.videoId)
            )
            scrobble(action: .start)
            return
        }

        guard let client = model.client else {
            isResolvingSources = false
            resolveError = "Core is unavailable."
            return
        }

        let episodesList = req.episodes.isEmpty ? currentRequest.episodes : req.episodes
        let hideAnime4k = req.isAnime && animeNo4kPref
        let savedURL = SourceAutoPickPlanner.extractSavedURL(
            from: client.progressFor(metaId: req.card.id),
            videoId: req.videoId
        )

        resolveTask = Task { @MainActor in
            if viewing.isRestricted {
                let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
                    req.card,
                    limit: viewing,
                    client: client,
                    allowNetworkRatings: true
                )
                guard !Task.isCancelled else { return }
                guard allowed else {
                    isResolvingSources = false
                    resolveError = ViewingLimit.notice
                    return
                }
                if let offline = model.downloadForVideo(req.videoId), offline.state == .done {
                    let localReq = offline.asPlaybackRequest(resumeAt: req.resumeAt)
                    let playback = PlaybackSessionRequest(
                        card: req.card,
                        videoId: req.videoId,
                        subtitle: req.subtitle ?? localReq.subtitle,
                        season: req.season ?? localReq.season,
                        episode: req.episode ?? localReq.episode,
                        episodeTitle: req.episodeTitle ?? localReq.episodeTitle,
                        source: localReq.source,
                        resumeAt: req.resumeAt,
                        episodes: episodesList,
                        isAnime: req.isAnime,
                        runtimeSec: req.runtimeSec
                    )
                    pendingResolveRequest = nil
                    currentRequest = playback
                    isResolvingSources = false
                    controller.start(request: playback, client: client, fresh: fresh)
                    attachWatchPartyIfNeeded(
                        videoId: playback.videoId,
                        notifyChanged: notifyPartyMediaChange && (!fresh || playback.videoId != initialRequest.videoId)
                    )
                    scrobble(action: .start)
                    return
                }
            }

            let result = await client.sourcesFor(
                kind: req.card.kind,
                videoId: req.videoId,
                device: model.currentDeviceCapabilities(),
                runtimeSec: req.runtimeSec,
                connectionMbps: nil,
                isAnime: req.isAnime
            )
            guard !Task.isCancelled else { return }

            let candidates = SourceAutoPickPlanner.buildCandidates(
                from: result.sources,
                settings: model.settings,
                isAnime: req.isAnime,
                hideAnime4k: hideAnime4k,
                savedSourceURL: savedURL,
                preferredBingeGroup: preferredBingeGroup,
                tracker: SourceReliabilityTracker.shared
            )

            guard let first = candidates.first else {
                isResolvingSources = false
                if result.asked.isEmpty {
                    resolveError = "No streaming add-ons are enabled."
                } else if result.hidden > 0 {
                    resolveError = "All \(result.hidden) sources are hidden by your filter settings."
                } else {
                    resolveError = "No playable sources found for this title."
                }
                return
            }

            let next = PlaybackSessionRequest(
                card: req.card,
                videoId: req.videoId,
                subtitle: req.subtitle,
                season: req.season,
                episode: req.episode,
                episodeTitle: req.episodeTitle,
                source: first,
                resumeAt: req.resumeAt,
                episodes: episodesList,
                isAnime: req.isAnime,
                candidates: candidates,
                runtimeSec: req.runtimeSec
            )
            let switchingEpisode = currentRequest.videoId != next.videoId
            pendingResolveRequest = nil
            currentRequest = next
            isResolvingSources = false
            controller.start(request: next, client: client, fresh: fresh)
            attachWatchPartyIfNeeded(videoId: next.videoId, notifyChanged: notifyPartyMediaChange && switchingEpisode)
            scrobble(action: .start)
        }
    }

    private func attachWatchPartyIfNeeded(videoId: String, notifyChanged: Bool) {
        guard model.watchParty.isInParty else { return }
        if notifyChanged {
            model.watchParty.notifyMediaChanged(media: currentPartyMedia, position: 0, paused: false)
        }
        model.watchParty.attachPlayer(controller, videoId: videoId)
        lastSeenPartyChatId = model.watchParty.state?.chat.last?.id
    }

    /// The up-next countdown ran out: the next episode plays. With Auto-Pick on it resolves & fails over
    /// directly inside the player (preferring the previous episode's `bingeGroup`); otherwise its sources open.
    /// After `stillWatchingAfter` episodes in a row without a touch, it asks first.
    private func autoAdvance(to ep: Episode) {
        let limit = model.settings.stillWatchingAfter
        if limit > 0 && autoAdvancedInRow >= limit {
            controller.setPaused(true)
            pendingAdvance = ep
            if reduceMotion {
                askingStillWatching = true
            } else {
                withAnimation(.easeOut(duration: 0.2)) { askingStillWatching = true }
            }
            return
        }
        autoAdvancedInRow += 1
        guard model.settings.autoPickSource else {
            openEpisodeSources(ep)
            return
        }
        let activeStreamJson = (controller.activeSource ?? currentRequest.source).streamJson
        let bingeGroup = SourceAutoPickPlanner.extractBingeGroup(from: activeStreamJson)
        let expectedRuntime = controller.duration > 0 ? controller.duration : currentRequest.runtimeSec

        controller.saveProgressNow()
        scrobble(action: .stop)

        let savedResume = model.progressForVideo(metaId: currentRequest.card.id, videoId: ep.id)
        let nextReq = SourceSheetRequest(
            card: currentRequest.card,
            videoId: ep.id,
            subtitle: "S\(ep.season):E\(ep.episode) · \(ep.title)",
            season: ep.season,
            episode: ep.episode,
            episodeTitle: ep.title,
            resumeAt: savedResume,
            runtimeSec: expectedRuntime,
            episodes: currentRequest.episodes,
            isAnime: currentRequest.isAnime,
            autoStart: true
        )
        resolveAndStart(nextReq, preferredBingeGroup: bingeGroup, fresh: true)
    }

    private var stillWatchingPrompt: some View {
        ZStack {
            Rectangle().fill(.ultraThinMaterial).overlay(Color.black.opacity(0.82)).ignoresSafeArea()
            VStack(spacing: 18) {
                Text("Are you still watching?")
                    .font(.polar(26, weight: .bold))
                    .foregroundStyle(.white)
                    .multilineTextAlignment(.center)
                Text(currentRequest.card.name)
                    .font(.polar(15))
                    .foregroundStyle(.white.opacity(0.6))
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 12) { stillWatchingButtons }
                    VStack(spacing: 10) { stillWatchingButtons }
                }
            }
            .padding(24)
        }
    }

    @ViewBuilder
    private var stillWatchingButtons: some View {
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

// MARK: - Directional Double-Tap Seek Ripple

private struct DoubleTapRippleOverlay: View {
    let side: SkipTransportButton.Direction
    let id: Int

    @State private var animate = false

    var body: some View {
        GeometryReader { geo in
            Circle()
                .fill(
                    RadialGradient(
                        colors: [Color.white.opacity(0.24), Color.white.opacity(0.06), .clear],
                        center: .center,
                        startRadius: 10,
                        endRadius: geo.size.height * 0.55
                    )
                )
                .frame(width: geo.size.height * 1.1, height: geo.size.height * 1.1)
                .scaleEffect(animate ? 1.15 : 0.45)
                .opacity(animate ? 0 : 1)
                .position(
                    x: side == .back ? geo.size.width * 0.16 : geo.size.width * 0.84,
                    y: geo.size.height * 0.5
                )
        }
        .ignoresSafeArea()
        .onAppear { trigger() }
        .onChange(of: id) { _, _ in trigger() }
    }

    private func trigger() {
        animate = false
        withAnimation(.easeOut(duration: 0.42)) {
            animate = true
        }
    }
}

// MARK: - Custom Netflix / Polarity Skip-10 Open-Arc Vector (`src/components/player/SkipTransport.tsx`)

/// Crisp 24×24 normalized open-arc + chevron arrowhead vector matching Netflix & old Polarity `SkipTransport.tsx`.
private struct SkipArcShape: Shape {
    func path(in rect: CGRect) -> Path {
        let s = min(rect.width, rect.height) / 24.0
        let ox = rect.midX - 12.0 * s
        let oy = rect.midY - 12.0 * s
        func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: ox + x * s, y: oy + y * s)
        }
        var p = Path()
        // Open circular arc: 3 o'clock sweeping 315° clockwise to 1:30, continuing into arrowhead tip (21, 8).
        p.addArc(
            center: pt(12, 12),
            radius: 9 * s,
            startAngle: .degrees(0),
            endAngle: .degrees(315),
            clockwise: false
        )
        p.addLine(to: pt(21, 8))
        // Arrowhead chevron: M21 3 v5 h-5
        p.move(to: pt(21, 3))
        p.addLine(to: pt(21, 8))
        p.addLine(to: pt(16, 8))
        return p
    }
}

/// Netflix / Polarity skip button: crisp custom open-arc vector that rotates ±38° and
/// slides the accumulated jump (`−10`, `+20`, `+30`) outward on tap or double-tap, folding back after 900ms.
private struct SkipTransportButton: View {
    enum Direction { case back, forward }

    let direction: Direction
    let seconds: Int
    let kick: Int
    let onlyWhenActive: Bool
    var compact: Bool = false
    var kickOffset: CGFloat = 48
    let onTap: () -> Void

    @Environment(\.motionReduced) private var reduceMotion
    @State private var isOut = false
    @State private var totalSeconds = 10
    @State private var arrowAngle: Double = 0
    @State private var totalScale: CGFloat = 1.0
    @State private var foldTask: Task<Void, Never>?

    var body: some View {
        let visible = !onlyWhenActive || isOut
        let arcSize: CGFloat = compact ? 40 : 46
        Button(action: onTap) {
            ZStack {
                SkipArcShape()
                    .stroke(
                        Color.white,
                        style: StrokeStyle(
                            lineWidth: compact ? 2.1 : 2.35,
                            lineCap: .round,
                            lineJoin: .round
                        )
                    )
                    .frame(width: arcSize, height: arcSize)
                    .scaleEffect(x: direction == .back ? -1 : 1, y: 1)
                    .rotationEffect(.degrees(reduceMotion ? 0 : arrowAngle))
                    .shadow(color: .black.opacity(0.45), radius: 4, y: 1)

                Text("\(seconds)")
                    .font(.polar(compact ? 12.5 : 14, weight: .semibold).monospacedDigit())
                    .foregroundStyle(.white)
                    .offset(y: 0.5)
                    .shadow(color: .black.opacity(0.45), radius: 3, y: 1)
                    .opacity(isOut ? 0 : 1)
                    .scaleEffect(isOut ? 0.65 : 1.0)

                Text("\(direction == .back ? "−" : "+")\(totalSeconds)")
                    .font(.polar(18, weight: .semibold).monospacedDigit())
                    .foregroundStyle(.white)
                    .shadow(color: .black.opacity(0.5), radius: 4, y: 1)
                    .scaleEffect(reduceMotion ? 1.0 : totalScale)
                    .offset(x: isOut ? (direction == .back ? -kickOffset : kickOffset) : 0)
                    .opacity(isOut ? 1 : 0)
            }
            .frame(width: 64, height: 64)
            .contentShape(Circle())
            .opacity(visible ? 1 : 0)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(direction == .back ? "Skip back \(seconds) seconds" : "Skip forward \(seconds) seconds")
        .onChange(of: kick) { oldVal, newVal in
            guard newVal > oldVal else { return }
            let delta = max(1, newVal - oldVal) * seconds
            totalSeconds = isOut ? (totalSeconds + delta) : delta

            if reduceMotion {
                isOut = true
                arrowAngle = 0
                totalScale = 1.0
            } else {
                withAnimation(.spring(duration: 0.24, bounce: 0.15)) {
                    isOut = true
                    arrowAngle = direction == .back ? -38 : 38
                    totalScale = 1.14
                }
                withAnimation(.easeOut(duration: 0.20).delay(0.11)) {
                    arrowAngle = 0
                    totalScale = 1.0
                }
            }

            foldTask?.cancel()
            foldTask = Task {
                try? await Task.sleep(for: .milliseconds(900))
                guard !Task.isCancelled else { return }
                if reduceMotion {
                    isOut = false
                } else {
                    withAnimation(.easeOut(duration: 0.22)) {
                        isOut = false
                    }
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
    let isAnime: Bool
    @Bindable var model: AppModel
    let onSelect: (Episode) -> Void
    var onDownloadStatus: ((String) -> Void)? = nil
    let onClose: () -> Void

    @State private var selectedSeason: UInt32 = 1
    @State private var progress: [String: Resume] = [:]
    @State private var resolvingDownloadIds: Set<String> = []
    @State private var downloadResolveTasks: [String: Task<Void, Never>] = [:]
    @Environment(\.polarSpoilers) private var spoilers
    @Environment(\.polarAccent) private var accentColor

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
                // Header: Season dropdown pill top-left, crisp 44x44 X top-right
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
                            .frame(minHeight: 44)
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
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Close Episodes")
                }
                .padding(.horizontal, 20)
                .padding(.top, 12)

                // Horizontal Episode Rail matching EpisodeRail.tsx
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
                        DispatchQueue.main.async {
                            proxy.scrollTo(currentVideoId, anchor: .leading)
                        }
                    }
                }

                Spacer(minLength: 0)
            }
        }
        .onDisappear {
            for task in downloadResolveTasks.values {
                task.cancel()
            }
            downloadResolveTasks.removeAll()
            resolvingDownloadIds.removeAll()
        }
    }

    private func episodeRailCard(_ ep: Episode, isPlaying: Bool) -> some View {
        let offline = model.downloadForVideo(ep.id)
        let isResolving = resolvingDownloadIds.contains(ep.id)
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
                                Rectangle().fill(accentColor).frame(width: geo.size.width * max(fraction, 0.03))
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
                if !state.unreleased {
                    Button {
                        handleEpisodeDownloadTap(ep, offline: offline)
                    } label: {
                        Group {
                            if isResolving || offline?.state == .downloading {
                                ProgressView()
                                    .tint(.white)
                                    .scaleEffect(0.75)
                            } else if offline?.state == .done {
                                Image(systemName: "arrow.down.circle.fill")
                                    .font(.polar(17, weight: .medium))
                                    .foregroundStyle(.green)
                            } else {
                                Image(systemName: "arrow.down.to.line")
                                    .font(.polar(16, weight: .medium))
                                    .foregroundStyle(.white.opacity(0.75))
                            }
                        }
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(isResolving || offline?.state == .downloading)
                    .accessibilityLabel(offline?.state == .done ? "Downloaded" : "Download episode \(ep.episode)")
                }
            }
            .padding(.vertical, -8)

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

    private func handleEpisodeDownloadTap(_ ep: Episode, offline: OfflineDownload?) {
        if offline?.state == .done {
            onSelect(ep)
            return
        }
        guard let client = model.client, !resolvingDownloadIds.contains(ep.id) else { return }
        resolvingDownloadIds.insert(ep.id)
        downloadResolveTasks[ep.id]?.cancel()
        downloadResolveTasks[ep.id] = Task { @MainActor in
            defer {
                resolvingDownloadIds.remove(ep.id)
                downloadResolveTasks.removeValue(forKey: ep.id)
            }
            let result = await client.sourcesFor(
                kind: card.kind,
                videoId: ep.id,
                device: model.currentDeviceCapabilities(),
                runtimeSec: nil,
                connectionMbps: nil,
                isAnime: isAnime
            )
            guard !Task.isCancelled else { return }
            if let best = result.sources.first(where: { !$0.source.otherEpisode })?.source {
                let req = SourceSheetRequest(
                    card: card,
                    videoId: ep.id,
                    subtitle: "S\(ep.season):E\(ep.episode) · \(ep.title)",
                    season: ep.season,
                    episode: ep.episode,
                    episodeTitle: ep.title,
                    resumeAt: 0,
                    episodes: episodes,
                    isAnime: isAnime
                )
                do {
                    _ = try model.startDownload(source: best, request: req)
                    onDownloadStatus?("Download started for S\(ep.season):E\(ep.episode)")
                } catch {
                    onDownloadStatus?(error.localizedDescription)
                }
            } else {
                onDownloadStatus?("No downloadable source found for S\(ep.season):E\(ep.episode)")
            }
        }
    }
}

/// A player control's press: it dims and gives a little under the finger.
struct PlayerActionPressStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduceMotion
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.6 : 1)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.92 : 1)
            .animation(reduceMotion ? nil : .spring(duration: 0.2, bounce: 0), value: configuration.isPressed)
    }
}
