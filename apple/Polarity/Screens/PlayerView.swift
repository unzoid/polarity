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

    @State private var controller = PolarPlayerController()
    @State private var gameController = GameControllerMonitor()
    @State private var currentRequest: PlaybackSessionRequest
    @State private var pendingResolveRequest: SourceSheetRequest?
    @State private var isResolvingSources: Bool
    @State private var resolveStatus: String = PolarL10n.string("apple_player.findingSource", defaultValue: "Finding source…")
    @State private var resolveError: String?
    @State private var resolveErrorKind: ResolveErrorKind = .generic
    @State private var resolveTask: Task<Void, Never>?
    @State private var playbackLimitTask: Task<Void, Never>?
    @State private var partySwitchTask: Task<Void, Never>?
    @State private var showControls = true
    @State private var mutedBeforeToggle: Double?
    @State private var touchLocked = false
    @State private var showUnlockChip = false
    @State private var unlockHintNudged = false
    @State private var lockChipTask: Task<Void, Never>?
    @State private var hideTask: Task<Void, Never>?
    @FocusState private var playerKeyboardFocused: Bool

    @State private var isScrubbing = false
    @State private var scrubOriginPosition: Double = 0
    @State private var scrubPreviewed = false
    @State private var backKick = 0
    @State private var forwardKick = 0
    @State private var rippleSide: SkipTransportButton.Direction?
    @State private var rippleID = 0
    @State private var lastDoubleTapSeekSide: SkipTransportButton.Direction?
    @State private var lastDoubleTapSeekAt: ContinuousClock.Instant?
    @State private var pendingSideTapSide: SkipTransportButton.Direction?
    @State private var pendingSideTapAt: ContinuousClock.Instant?
    @State private var pendingSideTapTask: Task<Void, Never>?
    @State private var lastHoldFastEndedAt: ContinuousClock.Instant?
    @State private var brightnessLevel: Double = PlayerSceneUtilities.screenBrightness
    @State private var initialSystemBrightness: Double?
    @State private var didAdjustBrightness = false
    @State private var didAttachVolumeControl = false
    @State private var isDraggingBrightnessRail = false
    @State private var dragHud: DragHud?
    @State private var dragHudHeld = false
    @State private var dragHudTask: Task<Void, Never>?
    @State private var dragStartValue: Double?
    @State private var panAxis: PanAxis?
    @State private var isHorizontalSeeking = false
    @State private var showSwipeSeekHud = false
    @State private var swipeSeekOrigin: Double = 0
    @State private var swipeSeekDuration: Double = 0
    @State private var swipeSeekLockDx: CGFloat = 0
    @State private var swipeSeekWasPlaying = false
    @State private var swipeSeekPreviewed = false
    @State private var swipeSeekTarget: Double = 0
    @State private var swipeSeekDelta: Double = 0
    @State private var swipeSeekBackward = false
    @State private var swipeSeekAtEdge = false
    @State private var swipeSeekEdgeBumps = 0
    @State private var lastSwipePreviewTime: Double = 0
    @State private var lastSwipePreviewAt: ContinuousClock.Instant = .now
    @State private var swipeSeekFadeTask: Task<Void, Never>?
    @State private var holdingFastSpeed = false
    @State private var fastSpeedTarget: Double = 2.0
    @GestureState private var isPanGestureActive = false
    @GestureState private var isHoldFastGestureActive = false
    @GestureState private var isMagnifying = false
    @State private var panCancelledByPinch = false
    @State private var toastMessage: String?
    @State private var toastTask: Task<Void, Never>?

    @State private var panel: PlayerPanel?
    @State private var showStats = false
    @State private var statsSnapshot: PlayerStatsSnapshot?
    @State private var ephemeralPartyChat: PartyChatInfo?
    @State private var partyToastTask: Task<Void, Never>?
    @State private var lastSeenPartyChatId: String?
    @State private var showingRatingPrompt = false
    @State private var deferredUpNextEpisode: Episode?
    @State private var deferredUpNextFromCredits = false
    @State private var ratedVideoIds: Set<String> = []
    @State private var copiedErrorDetails = false
    @State private var hasScrobbledStart = false
    @State private var hasScrobbledStop = false
    @State private var completedVideoId: String?

    /// Episodes played on by themselves since the last touch (Settings → Playback → Still Watching).
    @State private var autoAdvancedInRow = 0
    @State private var askingStillWatching = false
    @State private var pendingAdvance: Episode?
    @State private var pendingAdvanceFromCredits = false
    @State private var hapticCount = 0

    @State private var activeSheet: PlayerSheet?
    @State private var partySheetPosition: Double = 0
    @State private var deferredPartyPlayback: PartyPlaybackInfo?
    @State private var pendingPartyLinkConfirm: PendingPartyLinkConfirm?
    @State private var confirmedPartyLinkKeys: Set<String> = []
    @State private var lastHandledPartyMediaKey: String?
    @State private var pendingPartySwitchCode: String?
    @State private var switchSourceRequest: SourceSheetRequest?
    @State private var switchSourceIsPartyFollow = false
    @State private var openSettingsAfterSourceDismiss = false
    @State private var initialProgressByVideo: [String: [Resume]] = [:]

    /// What's open over the video (`OptionsOverlay.tsx`): every picker frosts the picture the same way.
    enum PlayerPanel: Equatable {
        case speed, tracks, options, episodes, party
    }

    enum ResolveErrorKind: Equatable {
        case generic, noAddons, allFiltered, viewingLimit
    }

    struct PendingPartyLinkConfirm: Identifiable, Equatable {
        let id = UUID()
        let playback: PartyPlaybackInfo
        let validatedURL: String
        let senderName: String?
    }

    private static let speedSteps: [Double] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0]

    private var showingEpisodesOverlay: Bool { panel == .episodes }

    private var isCastingOrPiP: Bool {
        controller.isExternalPlaybackActive || controller.isPiPActive
    }

    private var isInPostCredits: Bool {
        controller.inPostCreditsWindow
    }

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
            runtimeSec: autoRequest.runtimeSec,
            fillerEpisodeIDs: autoRequest.fillerEpisodeIDs
        )
        self.initialRequest = placeholder
        self.autoResolveRequest = autoRequest
        self._currentRequest = State(initialValue: placeholder)
        self._isResolvingSources = State(initialValue: true)
        self.model = model
    }

    private var seekStep: Int {
        max(model.settings.seekStep, 5)
    }

    private var formattedHeaderTitle: String {
        if let s = currentRequest.season, let e = currentRequest.episode {
            let code = L10n.Media.seasonEpisode(season: Int(s), episode: Int(e))
            if let epTitle = currentRequest.episodeTitle, !epTitle.isEmpty {
                return PolarL10n.format("apple_player.headerEpisodeQuoted", defaultValue: "%1$@ “%2$@”", code, epTitle)
            }
            return "\(code) · \(currentRequest.card.name)"
        }
        return currentRequest.card.name
    }

    private var partyLinkConfirmTitle: String {
        if let sender = pendingPartyLinkConfirm?.senderName, !sender.isEmpty {
            return PolarL10n.format("apple_player.partyMemberPutLink", defaultValue: "%1$@ put on a link", sender)
        }
        return PolarL10n.string("apple_player.partyPutLink", defaultValue: "The party put on a link")
    }

    private var partyLinkConfirmPresented: Binding<Bool> {
        Binding(
            get: { pendingPartyLinkConfirm != nil },
            set: { if !$0 { pendingPartyLinkConfirm = nil } }
        )
    }

    private var partyExitAlertPresented: Binding<Bool> {
        Binding(
            get: { activeSheet == nil && model.watchParty.exitNotice != nil },
            set: { if !$0 { model.watchParty.dismissExit() } }
        )
    }

    private var partySwitchAlertPresented: Binding<Bool> {
        Binding(
            get: { pendingPartySwitchCode != nil },
            set: { if !$0 { pendingPartySwitchCode = nil } }
        )
    }

    var body: some View {
        applyPresentations(
            to: applyPartyAlerts(
                to: applyWatchPartyObservers(
                    to: applyPlaybackObservers(
                        to: applyKeyboardControls(
                            to: applyLifecycle(to: playerRootStage)
                        )
                    )
                )
            )
        )
    }

    private var playerRootStage: some View {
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

            if isCastingOrPiP && resolveError == nil && controller.errorMessage == nil {
                Color(red: 10.0 / 255.0, green: 10.0 / 255.0, blue: 10.0 / 255.0)
                    .opacity(0.94)
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
                    .transition(.opacity.animation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui))
            }

            if !touchLocked && showControls && (panel == nil || panel == .speed) {
                controlsScrim
                    .transition(.opacity.animation(reduceMotion ? PolarMotion.reduced : .easeOut(duration: 0.2)))
            }

            GeometryReader { geo in
                let compact = geo.size.width < 460
                ZStack {
                    playerInteractiveLayers(size: geo.size, compact: compact)
                    playerTransientHuds(size: geo.size, compact: compact)
                }
            }

            playerPanelsOverlay
        }
        .statusBarHidden(true)
        .persistentSystemOverlays(.hidden)
        .environment(\.colorScheme, .dark)
        .preferredColorScheme(.dark)
    }

    @ViewBuilder
    private func playerInteractiveLayers(size: CGSize, compact: Bool) -> some View {
        gestureLayer(size: size)

        if let rippleSide, !reduceMotion {
            DoubleTapRippleOverlay(side: rippleSide, id: rippleID)
                .allowsHitTesting(false)
        }

        if isCastingOrPiP && resolveError == nil && controller.errorMessage == nil && panel == nil {
            castingStatusOverlay(compact: compact)
                .allowsHitTesting(!touchLocked)
                .transition(.opacity.animation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui))
                .zIndex(19)
        }

        if let error = resolveError ?? controller.errorMessage {
            errorOverlay(error, isResolveError: resolveError != nil)
                .zIndex(21)
        } else if (isResolvingSources || (controller.buffering && (!controller.loaded || !showControls || controller.isStalled))) && !isHorizontalSeeking && panel == nil {
            bufferingOverlay
                .zIndex(21)
        }

        if touchLocked {
            touchLockOverlay
                .zIndex(28)
        } else if showControls && (panel == nil || panel == .speed) {
            controlsOverlay(size: size, compact: compact)
                .transition(.opacity.animation(reduceMotion ? PolarMotion.reduced : .easeOut(duration: 0.2)))
        } else if !touchLocked && panel == nil && !isResolvingSources && !controller.buffering && resolveError == nil && controller.errorMessage == nil {
            hiddenSkipLayer(size: size, compact: compact)
        }
    }

    @ViewBuilder
    private func playerTransientHuds(size: CGSize, compact: Bool) -> some View {
        if showSwipeSeekHud, panel == nil, !touchLocked {
            VStack {
                HStack {
                    OutplayerSeekHud(
                        deltaSeconds: swipeSeekDelta,
                        isBackward: swipeSeekBackward,
                        targetSeconds: swipeSeekTarget,
                        durationSeconds: swipeSeekDuration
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

        if showStats, !showSwipeSeekHud, let stats = statsSnapshot, !touchLocked, panel == nil {
            VStack {
                HStack {
                    PlayerStatsHudView(stats: stats, controller: controller) {
                        showStats = false
                    }
                    Spacer()
                }
                .padding(.top, showControls ? 64 : 16)
                .padding(.leading, 16)
                Spacer()
            }
            .transition(.opacity)
            .zIndex(22)
        }

        if holdingFastSpeed {
            VStack {
                HStack(spacing: 6) {
                    Image(systemName: "forward.fill")
                        .font(.polar(12, weight: .bold))
                    Text(PolarL10n.format("apple_player.holdSpeedBadge", defaultValue: "%1$@× Speed", formatSpeedValue(fastSpeedTarget)))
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

        if let banner = toastMessage ?? controller.handoffStatusMessage ?? controller.lastAutoSkipNotice, panel == nil, !touchLocked {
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

        if let dragHud, panel == nil, !(dragHud.kind == .brightness && showControls) {
            let trackH = min(max(size.height * 0.34, 104), 148)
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
            .environment(\.layoutDirection, .leftToRight)
            .padding(.horizontal, compact ? 4 : 8)
            .transition(.opacity)
            .allowsHitTesting(false)
        }
    }

    @ViewBuilder
    private var playerPanelsOverlay: some View {
        if showingEpisodesOverlay {
            PlayerEpisodeRailOverlay(
                card: currentRequest.card,
                episodes: currentRequest.episodes,
                currentVideoId: currentRequest.videoId,
                clock: controller.clock,
                isAnime: currentRequest.isAnime,
                fillerEpisodeIDs: currentRequest.fillerEpisodeIDs,
                model: model,
                onSelect: { ep in
                    closePanel()
                    playEpisode(ep)
                },
                onDownloadStatus: { message in
                    showToast(message)
                },
                onClose: closePanel
            )
            .transition(.opacity.animation(reduceMotion ? PolarMotion.reduced : .easeOut(duration: 0.2)))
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
                currentPositionProvider: { controller.clock.position },
                onOpenSettings: {
                    closePanel()
                    hideTask?.cancel()
                    partySheetPosition = controller.clock.position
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

    private func applyLifecycle<V: View>(to content: V) -> some View {
        content
            .onAppear(perform: handlePlayerAppear)
            .onDisappear(perform: handlePlayerDisappear)
            .onChange(of: scenePhase) { _, phase in
                if phase != .active {
                    controller.saveProgressNow(flush: true)
                    cancelTransientGestures()
                    if didAdjustBrightness, let initial = initialSystemBrightness {
                        PlayerSceneUtilities.setScreenBrightness(initial)
                    }
                    if didAttachVolumeControl {
                        PlayerSceneUtilities.detachVolumeControl()
                        didAttachVolumeControl = false
                    }
                } else {
                    if didAdjustBrightness {
                        PlayerSceneUtilities.setScreenBrightness(brightnessLevel)
                    } else {
                        let current = PlayerSceneUtilities.screenBrightness
                        initialSystemBrightness = current
                        brightnessLevel = current
                    }
                    if !didAttachVolumeControl {
                        PlayerSceneUtilities.attachVolumeControl()
                        didAttachVolumeControl = true
                    }
                    restoreKeyboardFocus()
                }
            }
            .onChange(of: isPanGestureActive) { _, isActive in
                if !isActive && (panAxis != nil || isHorizontalSeeking) {
                    cancelTransientGestures()
                }
                if !isActive && !isMagnifying && panCancelledByPinch {
                    panCancelledByPinch = false
                }
            }
            .onChange(of: isMagnifying) { _, magnifying in
                if !magnifying && !isPanGestureActive && panCancelledByPinch {
                    panCancelledByPinch = false
                }
            }
            .onChange(of: isHoldFastGestureActive) { _, isActive in
                if !isActive && holdingFastSpeed {
                    holdingFastSpeed = false
                    lastHoldFastEndedAt = .now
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
                    statsSnapshot = await controller.collectStatsAsync()
                    try? await Task.sleep(for: .seconds(1))
                }
            }
    }

    private func applyKeyboardControls<V: View>(to content: V) -> some View {
        content
            .focusable()
            .focused($playerKeyboardFocused)
            .focusEffectDisabled()
            .onKeyPress(.space) {
                guard panel != .party, activeSheet == nil, switchSourceRequest == nil else { return .ignored }
                if touchLocked { revealUnlockChip(); return .handled }
                toggleLocalPlayPause()
                return .handled
            }
            .onKeyPress(.leftArrow) {
                guard panel != .party, activeSheet == nil, switchSourceRequest == nil else { return .ignored }
                if touchLocked { revealUnlockChip(); return .handled }
                triggerSeek(direction: .back)
                return .handled
            }
            .onKeyPress(.rightArrow) {
                guard panel != .party, activeSheet == nil, switchSourceRequest == nil else { return .ignored }
                if touchLocked { revealUnlockChip(); return .handled }
                triggerSeek(direction: .forward)
                return .handled
            }
            .onKeyPress(.upArrow) {
                guard panel != .party, activeSheet == nil, switchSourceRequest == nil else { return .ignored }
                if touchLocked { revealUnlockChip(); return .handled }
                stepVolume(by: 10)
                return .handled
            }
            .onKeyPress(.downArrow) {
                guard panel != .party, activeSheet == nil, switchSourceRequest == nil else { return .ignored }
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
            .onKeyPress(characters: CharacterSet(charactersIn: "mMpPiIsSfFcCjJlLnN[]")) { press in
                handleCharacterKeyPress(press)
            }
    }

    private func applyPlaybackObservers<V: View>(to content: V) -> some View {
        content
            .onChange(of: controller.loaded) { _, isLoaded in
                if isLoaded && controller.duration > 0 && !controller.paused {
                    scrobble(action: .start)
                }
            }
            .onChange(of: controller.hasKnownDuration) { _, hasDuration in
                if hasDuration && controller.loaded && !controller.paused && !hasScrobbledStart {
                    scrobble(action: .start)
                }
            }
            .onChange(of: controller.paused) { _, isPaused in
                if !isHorizontalSeeking && !isScrubbing {
                    scrobble(action: isPaused ? .pause : .start)
                }
                if isPaused {
                    hideTask?.cancel()
                } else if showControls {
                    scheduleAutoHide()
                }
            }
            .onChange(of: controller.ended) { _, didEnd in
                if didEnd {
                    if let completed = controller.makeCompletedResume() {
                        model.markWatched(resume: completed)
                        completedVideoId = currentRequest.videoId
                    }
                    scrobble(action: .stop, forceComplete: true)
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
            .onChange(of: controller.upNextRemaining) { _, remaining in
                handleUpNextRemainingChange(remaining)
            }
            .onChange(of: controller.speed) { _, speed in
                guard !model.watchParty.isInParty,
                      model.settings.rememberSpeed,
                      abs(model.settings.playbackSpeed - speed) > 0.001 else { return }
                var next = model.settings
                next.playbackSpeed = speed
                model.saveSettings(next)
            }
    }

    private func applyWatchPartyObservers<V: View>(to content: V) -> some View {
        content
            .onChange(of: model.watchParty.isInParty) { _, active in
                handleWatchPartyActiveChange(active)
            }
            .onChange(of: model.watchParty.roomMediaChangeToken) { _, _ in
                handleWatchPartyRoomMediaChange()
            }
            .onChange(of: model.pendingPartyCode) { _, _ in
                handlePendingPartyCodeIfNeeded()
            }
            .onChange(of: model.watchParty.state?.chat.last?.id) { _, latestId in
                handleWatchPartyChatChange(latestId)
            }
            .onChange(of: activeSheet) { _, sheet in
                if sheet != nil {
                    hideTask?.cancel()
                } else {
                    scheduleAutoHide()
                    restoreKeyboardFocus()
                }
            }
    }

    private func applyPartyAlerts<V: View>(to content: V) -> some View {
        content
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
            .alert(
                partyLinkConfirmTitle,
                isPresented: partyLinkConfirmPresented,
                presenting: pendingPartyLinkConfirm
            ) { confirm in
                Button(L10n.Detail.play) {
                    pendingPartyLinkConfirm = nil
                    confirmAndPlayPartyLink(confirm)
                }
                Button(PolarL10n.string("apple_player.notNow", defaultValue: "Not Now"), role: .cancel) {
                    pendingPartyLinkConfirm = nil
                }
            } message: { confirm in
                Text(
                    PolarL10n.format(
                        "apple_player.partyLinkConfirmMessage",
                        defaultValue: "Your app opens it itself, from this address:\n\n%1$@\n\nPlay it only if you trust where it goes.",
                        confirm.validatedURL
                    )
                )
            }
            .alert(PolarL10n.string("apple_player.watchPartyEnded", defaultValue: "Watch Party Ended"), isPresented: partyExitAlertPresented) {
                Button(L10n.Common.ok, role: .cancel) {
                    model.watchParty.dismissExit()
                }
            } message: {
                Text(model.watchParty.exitNotice?.text ?? "")
            }
            .alert(PolarL10n.string("apple_player.switchWatchPartyTitle", defaultValue: "Switch Watch Party?"), isPresented: partySwitchAlertPresented) {
                Button(PolarL10n.string("apple_player.switchRooms", defaultValue: "Switch Rooms"), role: .destructive) {
                    if let code = pendingPartySwitchCode {
                        pendingPartySwitchCode = nil
                        model.watchParty.leaveParty()
                        model.pendingPartyCode = code
                        openWatchPartySheet()
                    }
                }
                Button(PolarL10n.string("apple_player.stay", defaultValue: "Stay"), role: .cancel) {
                    pendingPartySwitchCode = nil
                }
            } message: {
                Text(
                    PolarL10n.format(
                        "apple_player.switchWatchPartyMessage",
                        defaultValue: "Leave Watch Party %1$@ and join %2$@?",
                        model.watchParty.state?.code ?? "",
                        pendingPartySwitchCode ?? ""
                    )
                )
            }
    }

    private func applyPresentations<V: View>(to content: V) -> some View {
        content
            .sheet(item: $activeSheet, onDismiss: {
                if let pendingParty = deferredPartyPlayback {
                    deferredPartyPlayback = nil
                    handlePartyPlaybackRequest(pendingParty)
                } else {
                    handleWatchPartyRoomMediaChange()
                }
                restoreKeyboardFocus()
            }) { sheet in
                Group {
                    switch sheet {
                    case .party:
                        WatchPartySheetView(
                            model: model,
                            currentMedia: currentRequest.card.id.hasPrefix("local:") ? nil : currentPartyMedia,
                            currentPosition: partySheetPosition,
                            currentPaused: controller.paused,
                            onSwitchToPartyMedia: { pb in
                                // `WatchPartySheetView` already validated and prompted `LinkConfirm` before handing off,
                                // so record the trusted key to avoid prompting a duplicate confirmation alert.
                                if let rawURL = pb.media.url?.trimmingCharacters(in: .whitespacesAndNewlines),
                                   !rawURL.isEmpty {
                                    let checked = checkPartyLink(input: rawURL)
                                    if checked.ok {
                                        confirmedPartyLinkKeys.insert("\(pb.media.videoId)|\(checked.urlOrReason)")
                                    }
                                }
                                deferredPartyPlayback = pb
                            },
                            currentPositionProvider: { controller.clock.position },
                            onRequestShellModalDismiss: {
                                dismissPlayerForShellModal()
                            }
                        )
                    }
                }
                .polarPreferences(model.appearancePreferences)
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
                .presentationBackground(PolarColors.sheet)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
            }
            .fullScreenCover(item: $switchSourceRequest, onDismiss: {
                if openSettingsAfterSourceDismiss {
                    openSettingsAfterSourceDismiss = false
                    closeAndOpenSettings()
                } else {
                    scheduleAutoHide()
                    restoreKeyboardFocus()
                    handleWatchPartyRoomMediaChange()
                }
            }) { req in
                SourcesOverlayView(
                    request: req,
                    model: model,
                    currentSourceURL: currentRequest.source.url,
                    currentSourceKey: SourceIdentity.key(for: currentRequest.source),
                    progressSnapshot: initialProgressByVideo[req.videoId],
                    onSelectSource: { chosen in
                        handleSourceOverlaySelection(req: req, chosen: chosen)
                    },
                    onRequestSettings: {
                        openSettingsAfterSourceDismiss = true
                    }
                )
            }
            .task(id: currentRequest.videoId) {
                let vid = currentRequest.videoId
                guard initialProgressByVideo[vid] == nil, let client = model.client else { return }
                let metaId = currentRequest.card.id
                let snapshot = await Task.detached(priority: .userInitiated) {
                    client.progressFor(metaId: metaId)
                }.value
                guard !Task.isCancelled else { return }
                if initialProgressByVideo[vid] == nil {
                    initialProgressByVideo[vid] = snapshot
                }
            }
    }

    // MARK: Lifecycle & Observer Handlers

    private func handlePlayerAppear() {
        let initial = PlayerSceneUtilities.screenBrightness
        initialSystemBrightness = initial
        brightnessLevel = initial
        didAdjustBrightness = false
        if !didAttachVolumeControl {
            PlayerSceneUtilities.attachVolumeControl()
            didAttachVolumeControl = true
        }
        controller.suppressAutoSkip = model.watchParty.isInParty
        applyPlayerPreferences(isAnime: currentRequest.isAnime)
        controller.tune = PlayerTuneState.loadSaved()
        controller.onRequestNextEpisode = {
            if let nextEp = currentRequest.nextEpisode {
                autoAdvancedInRow = 0
                autoAdvance(to: nextEp, fromCredits: false)
            }
        }
        controller.onRequestPreviousEpisode = {
            if controller.position <= 5, let prevEp = currentRequest.previousEpisode {
                playEpisode(prevEp)
            } else {
                controller.seek(to: 0)
                model.watchParty.notifyLocalSeek(to: 0)
            }
        }
        if let autoReq = autoResolveRequest {
            resolveAndStart(autoReq, preferredBingeGroup: nil, fresh: true)
        } else {
            let viewing = ViewingLimit.active(for: model)
            let isLocalFile = currentRequest.card.id.hasPrefix("local:") && currentRequest.source.url.hasPrefix("file://")
            if viewing.isRestricted && !isLocalFile {
                isResolvingSources = true
                resolveStatus = PolarL10n.string("apple_player.checkingViewingLimit", defaultValue: "Checking viewing limit…")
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
                        resolveErrorKind = .viewingLimit
                        resolveError = ViewingLimit.notice
                        return
                    }
                    resetScrobbleTracking()
                    controller.start(request: currentRequest, client: model.client)
                    if model.watchParty.isInParty {
                        model.watchParty.attachPlayer(controller, videoId: currentRequest.videoId)
                        lastSeenPartyChatId = model.watchParty.state?.chat.last?.id
                    }
                }
            } else {
                resetScrobbleTracking()
                controller.start(request: currentRequest, client: model.client)
                if model.watchParty.isInParty {
                    model.watchParty.attachPlayer(controller, videoId: currentRequest.videoId)
                    lastSeenPartyChatId = model.watchParty.state?.chat.last?.id
                }
            }
        }
        gameController.onAction = { action in
            handleExternalAction(action)
        }
        gameController.onConnectionChange = { name, connected in
            guard gameController.controllerAlertsEnabled else { return }
            showToast(
                connected
                    ? PolarL10n.format("apple_player.controllerConnected", defaultValue: "%1$@ connected", name)
                    : PolarL10n.format("apple_player.controllerDisconnected", defaultValue: "%1$@ disconnected", name)
            )
        }
        gameController.onSkipIntro = {
            if touchLocked { revealUnlockChip(); return }
            guard !hasBlockingControllerOverlay, panel == nil else { return }
            if let skip = controller.activeSkip {
                controller.skipActiveSegment()
                model.watchParty.notifyLocalSeek(to: skip.endSeconds + 0.05)
                PolarHaptics.impact(.light)
            }
        }
        gameController.onToggleTracks = {
            if touchLocked { revealUnlockChip(); return }
            guard !hasBlockingControllerOverlay else { return }
            if panel == .tracks {
                closePanel()
            } else {
                openPanel(.tracks)
            }
        }
        gameController.onNextEpisode = {
            if touchLocked { revealUnlockChip(); return }
            guard !hasBlockingControllerOverlay, panel == nil else { return }
            if let nextEp = currentRequest.nextEpisode {
                playEpisode(nextEp)
            }
        }
        gameController.start()
        restoreKeyboardFocus()
        scheduleAutoHide()
        handlePendingPartyCodeIfNeeded()
    }

    private func handlePlayerDisappear() {
        cancelTransientGestures()
        if didAdjustBrightness, let initial = initialSystemBrightness {
            PlayerSceneUtilities.setScreenBrightness(initial)
            didAdjustBrightness = false
        }
        if didAttachVolumeControl {
            PlayerSceneUtilities.detachVolumeControl()
            didAttachVolumeControl = false
        }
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
        gameController.onConnectionChange = nil
        gameController.onSkipIntro = nil
        gameController.onToggleTracks = nil
        gameController.onNextEpisode = nil
        gameController.stop()
        scrobble(action: .stop)
        model.watchParty.detachPlayer()
        controller.close()
    }

    private func handleCharacterKeyPress(_ press: KeyPress) -> KeyPress.Result {
        guard activeSheet == nil, switchSourceRequest == nil else { return .ignored }
        let ch = press.characters.lowercased()
        if panel == .party { return .ignored }
        if panel != nil && !(panel == .tracks && ch == "c") && !(panel == .speed && (ch == "[" || ch == "]")) {
            return .ignored
        }
        if touchLocked { revealUnlockChip(); return .handled }
        switch ch {
        case "m":
            toggleMute()
            return .handled
        case "p":
            if model.watchParty.isInParty {
                if panel == .party {
                    closePanel()
                } else {
                    openPanel(.party)
                }
            } else {
                openWatchPartySheet()
            }
            return .handled
        case "i":
            showStats.toggle()
            return .handled
        case "s":
            if let skip = controller.activeSkip {
                controller.skipActiveSegment()
                model.watchParty.notifyLocalSeek(to: skip.endSeconds + 0.05)
                return .handled
            }
            return .ignored
        case "f":
            toggleZoomFill()
            return .handled
        case "c":
            if panel == .tracks {
                closePanel()
            } else {
                openPanel(.tracks)
            }
            return .handled
        case "j":
            triggerSeek(direction: .back)
            return .handled
        case "l":
            triggerSeek(direction: .forward)
            return .handled
        case "[":
            stepPlaybackSpeed(delta: -1)
            return .handled
        case "]":
            stepPlaybackSpeed(delta: 1)
            return .handled
        case "n":
            if let nextEp = currentRequest.nextEpisode {
                playEpisode(nextEp)
                return .handled
            }
            return .ignored
        default:
            return .ignored
        }
    }

    private func handleWatchPartyActiveChange(_ active: Bool) {
        controller.suppressAutoSkip = active
        if active {
            model.watchParty.attachPlayer(controller, videoId: currentRequest.videoId)
            lastSeenPartyChatId = model.watchParty.state?.chat.last?.id
        } else {
            model.watchParty.detachPlayer()
            partyToastTask?.cancel()
            ephemeralPartyChat = nil
            lastSeenPartyChatId = nil
            pendingPartyLinkConfirm = nil
            lastHandledPartyMediaKey = nil
            if panel == .party {
                panel = nil
            }
        }
    }

    private func handleWatchPartyChatChange(_ latestId: String?) {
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

    private func handleUpNextRemainingChange(_ remaining: Int?) {
        if showingRatingPrompt {
            if remaining != nil, let nextEp = currentRequest.nextEpisode {
                deferredUpNextEpisode = nextEp
                deferredUpNextFromCredits = true
                controller.cancelUpNext()
            }
            return
        }
        guard !isInPostCredits else { return }
        if remaining == 0, let nextEp = currentRequest.nextEpisode {
            if maybeShowPostWatchRating(pendingNextEpisode: nextEp, fromCredits: true) {
                return
            }
            autoAdvance(to: nextEp, fromCredits: true)
        }
    }

    private func handleSourceOverlaySelection(req: SourceSheetRequest, chosen: Source) {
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
        resolveErrorKind = .generic
        let sameVideo = req.videoId == currentRequest.videoId
        let hadNoSource = currentRequest.source.url.isEmpty
        if !sameVideo && !hadNoSource {
            if completedVideoId != currentRequest.videoId {
                controller.saveProgressNow(flush: true)
            }
            scrobble(action: .stop)
        }
        if !sameVideo {
            completedVideoId = nil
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
            runtimeSec: req.runtimeSec ?? currentRequest.runtimeSec,
            fillerEpisodeIDs: req.fillerEpisodeIDs.isEmpty ? currentRequest.fillerEpisodeIDs : req.fillerEpisodeIDs
        )
        applyPlayerPreferences(isAnime: nextReq.isAnime)
        currentRequest = nextReq
        if !sameVideo || hadNoSource {
            resetScrobbleTracking()
        }
        controller.start(request: nextReq, client: model.client, fresh: !sameVideo || hadNoSource)
        if !sameVideo || hadNoSource {
            if model.watchParty.isInParty {
                if !sameVideo && !followingParty {
                    model.watchParty.notifyMediaChanged(media: currentPartyMedia, position: 0, paused: false)
                }
                model.watchParty.attachPlayer(controller, videoId: nextReq.videoId)
                lastSeenPartyChatId = model.watchParty.state?.chat.last?.id
            }
        }
    }

    // MARK: Gesture Layer

    private func cycleTimeDisplay() {
        let order = ["remaining", "elapsed", "endsAt"]
        let at = order.firstIndex(of: model.settings.timeDisplay == "total" ? "elapsed" : model.settings.timeDisplay) ?? 0
        var next = model.settings
        next.timeDisplay = order[(at + 1) % order.count]
        model.saveSettings(next)
        PolarHaptics.selection()
    }

    private func toggleControlsVisibility() {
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

    private func cancelPendingSideTap() {
        pendingSideTapTask?.cancel()
        pendingSideTapTask = nil
        pendingSideTapSide = nil
        pendingSideTapAt = nil
    }

    private func handleVideoSurfaceTap(at location: CGPoint, size: CGSize) {
        autoAdvancedInRow = 0
        if holdingFastSpeed || isHorizontalSeeking || panAxis != nil || isMagnifying {
            return
        }
        if let holdEnded = lastHoldFastEndedAt, ContinuousClock.now - holdEnded < .milliseconds(140) {
            return
        }
        if touchLocked {
            cancelPendingSideTap()
            revealUnlockChip()
            return
        }
        if panel == .speed {
            cancelPendingSideTap()
            closePanel()
            return
        }

        let width = max(size.width, 1)
        let sideZoneFraction: CGFloat = 1.0 / 3.0
        let inLeftZone = location.x < width * sideZoneFraction
        let inRightZone = location.x > width * (1.0 - sideZoneFraction)

        // Center third responds on frame 0 with zero double-tap wait.
        guard inLeftZone || inRightZone else {
            cancelPendingSideTap()
            lastDoubleTapSeekSide = nil
            lastDoubleTapSeekAt = nil
            toggleControlsVisibility()
            return
        }

        let tapSide: SkipTransportButton.Direction = inLeftZone ? .back : .forward
        let now = ContinuousClock.now

        // Rapid continuation taps within 650ms of a double-tap seek accumulate ±20s/±30s immediately.
        if panel == nil,
           let lastSide = lastDoubleTapSeekSide,
           let lastAt = lastDoubleTapSeekAt,
           lastSide == tapSide,
           now - lastAt < .milliseconds(650) {
            cancelPendingSideTap()
            lastDoubleTapSeekAt = now
            triggerSeek(direction: tapSide, withRipple: true)
            return
        }

        // Second tap on the same skip zone within 230ms: cancel pending HUD toggle and skip
        // cleanly without flickering the HUD.
        if panel == nil,
           let pendingSide = pendingSideTapSide,
           let pendingAt = pendingSideTapAt,
           pendingSide == tapSide,
           now - pendingAt < .milliseconds(230) {
            cancelPendingSideTap()
            lastDoubleTapSeekSide = tapSide
            lastDoubleTapSeekAt = now
            triggerSeek(direction: tapSide, withRipple: true)
            return
        }

        // First tap in a side skip zone: use a crisp 230ms window instead of UIKit's ~350ms
        // double-tap failure timeout so double-tap skip stays flicker-free and single-taps feel snappy.
        cancelPendingSideTap()
        lastDoubleTapSeekSide = nil
        lastDoubleTapSeekAt = nil
        pendingSideTapSide = tapSide
        pendingSideTapAt = now
        pendingSideTapTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(230))
            guard !Task.isCancelled,
                  !touchLocked,
                  panel == nil,
                  !holdingFastSpeed,
                  !isHorizontalSeeking,
                  panAxis == nil,
                  !isMagnifying
            else { return }
            pendingSideTapTask = nil
            pendingSideTapSide = nil
            pendingSideTapAt = nil
            toggleControlsVisibility()
        }
    }

    private func gestureLayer(size: CGSize) -> some View {
        Color.clear
            .contentShape(Rectangle())
            .onTapGesture(count: 1) { location in
                handleVideoSurfaceTap(at: location, size: size)
            }
            .gesture(
                DragGesture(minimumDistance: 14)
                    .updating($isPanGestureActive) { _, state, _ in
                        state = true
                    }
                    .onChanged { value in
                        guard !touchLocked, !holdingFastSpeed, !isMagnifying, !panCancelledByPinch, panel == nil else { return }
                        if panAxis == nil {
                            // Exclude system edges (Control Center, home indicator, portrait back-swipe).
                            let start = value.startLocation
                            guard start.y >= 48, start.y <= size.height - 44 else { return }
                            let isPortrait = size.height > size.width
                            if isPortrait && (start.x < 20 || start.x > size.width - 20) { return }

                            let absX = abs(value.translation.width)
                            let absY = abs(value.translation.height)
                            guard hypot(absX, absY) >= 14 else { return }
                            cancelPendingSideTap()

                            if absX > absY * 1.25 && controller.duration > 0 {
                                panAxis = .seek
                                swipeSeekFadeTask?.cancel()
                                swipeSeekOrigin = controller.position
                                swipeSeekDuration = controller.duration
                                swipeSeekLockDx = value.translation.width
                                // Never pause locally during Watch Party swipe-seek so WatchPartySession doesn't broadcast Pause room-wide.
                                swipeSeekWasPlaying = !controller.paused && !model.watchParty.isInParty
                                swipeSeekPreviewed = false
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
                                PolarHaptics.impact(.soft)
                            } else if absY > absX * 1.25 {
                                if start.x < size.width * 0.45 {
                                    panAxis = .brightness
                                    brightnessLevel = PlayerSceneUtilities.screenBrightness
                                    dragStartValue = brightnessLevel
                                } else if start.x > size.width * 0.55 {
                                    panAxis = .volume
                                    if controller.prefersHardwareVolumeSwipe {
                                        dragStartValue = controller.systemVolume
                                    } else {
                                        let maxVol = controller.maxSoftwareVolume
                                        dragStartValue = min(controller.volume, maxVol) / maxVol
                                    }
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

                            if !model.watchParty.isInParty {
                                let now = ContinuousClock.now
                                if now - lastSwipePreviewAt >= .milliseconds(180),
                                   abs(target - lastSwipePreviewTime) >= 1.0 {
                                    lastSwipePreviewAt = now
                                    lastSwipePreviewTime = target
                                    swipeSeekPreviewed = true
                                    controller.seekPreview(to: target)
                                }
                            }
                        case .brightness:
                            guard let base = dragStartValue else { return }
                            let deltaFraction = Double(-value.translation.height) / max(Double(size.height) * 0.58, 190)
                            let next = min(max(base + deltaFraction, 0.02), 1.0)
                            brightnessLevel = next
                            didAdjustBrightness = true
                            PlayerSceneUtilities.setScreenBrightness(next)
                            showLevelHud(DragHud(kind: .brightness, fraction: next))
                        case .volume:
                            guard let base = dragStartValue else { return }
                            let deltaFraction = Double(-value.translation.height) / max(Double(size.height) * 0.58, 190)
                            let next = min(max(base + deltaFraction, 0.0), 1.0)
                            if controller.prefersHardwareVolumeSwipe {
                                controller.setSystemVolume(next)
                            } else {
                                controller.setVolume(next * controller.maxSoftwareVolume)
                            }
                            showLevelHud(DragHud(kind: .volume, fraction: next))
                        }
                    }
                    .onEnded { _ in
                        if isMagnifying || panCancelledByPinch {
                            cancelTransientGestures()
                            if !isMagnifying {
                                panCancelledByPinch = false
                            }
                            return
                        }
                        let endedAxis = panAxis
                        panAxis = nil
                        dragStartValue = nil
                        if endedAxis == .seek {
                            let finalTarget = swipeSeekTarget
                            let resumeAfter = swipeSeekWasPlaying
                            isHorizontalSeeking = false
                            swipeSeekPreviewed = false
                            swipeSeekAtEdge = false
                            controller.seek(to: finalTarget)
                            model.watchParty.notifyLocalSeek(to: finalTarget)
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
                              !model.watchParty.isInParty,
                              controller.speed < 2.99
                        else { return }
                        if case .second(true, _) = value, !holdingFastSpeed {
                            cancelPendingSideTap()
                            let nextFast = controller.speed >= 2.0 ? min(3.0, controller.speed + 0.5) : 2.0
                            fastSpeedTarget = nextFast
                            holdingFastSpeed = true
                            controller.setTemporarySpeed(nextFast)
                            PolarHaptics.impact(.light)
                            if showControls {
                                showControls = false
                            }
                        }
                    }
                    .onEnded { _ in
                        if holdingFastSpeed {
                            holdingFastSpeed = false
                            lastHoldFastEndedAt = .now
                            controller.setTemporarySpeed(nil)
                        }
                    }
            )
            .simultaneousGesture(
                MagnifyGesture()
                    .updating($isMagnifying) { _, state, _ in
                        state = true
                    }
                    .onChanged { _ in
                        if !panCancelledByPinch {
                            panCancelledByPinch = true
                            if panAxis != nil || isHorizontalSeeking {
                                cancelTransientGestures()
                            } else {
                                cancelPendingSideTap()
                            }
                        }
                    }
                    .onEnded { value in
                        cancelPendingSideTap()
                        let allowPinch = !touchLocked && panel == nil
                        Task { @MainActor in
                            await Task.yield()
                            panCancelledByPinch = false
                        }
                        guard allowPinch else { return }
                        guard value.magnification > 1.08 || value.magnification < 0.92 else { return }
                        let fill = value.magnification > 1.08
                        var next = controller.tune
                        next.zoomFill = fill
                        next.aspectMode = fill ? .fill : .fit
                        controller.applyTune(next)
                        PolarHaptics.impact(.light)
                        showToast(
                            fill
                                ? PolarL10n.string("apple_player.zoomToFill", defaultValue: "Zoom to Fill")
                                : PolarL10n.string("apple_player.fitToScreen", defaultValue: "Fit to Screen")
                        )
                    }
            )
            .environment(\.layoutDirection, .leftToRight)
            .sensoryFeedback(.impact(flexibility: .soft), trigger: hapticCount)
    }

    private func triggerSeek(direction: SkipTransportButton.Direction, withRipple: Bool = false) {
        let delta = direction == .back ? -Double(seekStep) : Double(seekStep)
        let target = max(0, controller.duration > 0 ? min(controller.duration, controller.position + delta) : controller.position + delta)
        controller.seek(to: target)
        model.watchParty.notifyLocalSeek(to: target)
        if withRipple {
            PolarHaptics.impact(.rigid)
        } else {
            PolarHaptics.impact(.light)
        }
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

    // MARK: AirPlay / Picture in Picture Status Overlay

    private func castingStatusOverlay(compact: Bool) -> some View {
        let isAirPlay = controller.isExternalPlaybackActive
        let iconName = isAirPlay ? "airplayvideo" : "pip.fill"
        let heading = isAirPlay
            ? PolarL10n.string("apple_player.playingOnAirPlay", defaultValue: "Playing on AirPlay")
            : PolarL10n.string("apple_player.playingInPiP", defaultValue: "Playing in Picture in Picture")

        return Group {
            if showControls && !touchLocked {
                // Compact status banner tucked cleanly above center transport while controls are visible.
                VStack {
                    HStack(spacing: 10) {
                        Image(systemName: iconName)
                            .font(.polar(15, weight: .semibold))
                            .foregroundStyle(accentColor)
                        Text(heading)
                            .font(.polar(13.5, weight: .semibold))
                            .foregroundStyle(.white)
                            .lineLimit(1)
                        if !isAirPlay {
                            Button {
                                controller.togglePictureInPicture()
                                PolarHaptics.impact(.light)
                            } label: {
                                Text(PolarL10n.string("apple_player.returnAction", defaultValue: "Return"))
                                    .font(.polar(12.5, weight: .bold))
                                    .foregroundStyle(PolarColors.onArtworkPillInk)
                                    .padding(.horizontal, 12)
                                    .frame(minHeight: 32)
                                    .background(PolarColors.onArtworkPillLight, in: Capsule())
                                    .frame(minWidth: 44, minHeight: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(PolarPressStyle())
                            .padding(.vertical, -6)
                        } else if controller.isUsingAVHandoff {
                            Button {
                                controller.returnFromAVHandoffToLibmpv()
                                PolarHaptics.impact(.light)
                            } label: {
                                Text(PolarL10n.string("apple_player.thisDevice", defaultValue: "This Device"))
                                    .font(.polar(12.5, weight: .bold))
                                    .foregroundStyle(PolarColors.onArtworkPillInk)
                                    .padding(.horizontal, 12)
                                    .frame(minHeight: 32)
                                    .background(PolarColors.onArtworkPillLight, in: Capsule())
                                    .frame(minWidth: 44, minHeight: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(PolarPressStyle())
                            .padding(.vertical, -6)
                        }
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(Color.white.opacity(0.10), in: Capsule())
                    .overlay(Capsule().strokeBorder(Color.white.opacity(0.14), lineWidth: 0.75))
                    .padding(.top, compact ? 64 : 70)
                    Spacer()
                }
            } else {
                // Full centered dark status overlay when controls are hidden (or touch locked).
                VStack(spacing: 14) {
                    Image(systemName: iconName)
                        .font(.system(size: compact ? 40 : 48, weight: .regular))
                        .foregroundStyle(accentColor)

                    VStack(spacing: 4) {
                        Text(heading)
                            .font(.polar(compact ? 18 : 20, weight: .bold))
                            .foregroundStyle(.white)
                            .multilineTextAlignment(.center)
                        Text(formattedHeaderTitle)
                            .font(.polar(13.5, weight: .medium))
                            .foregroundStyle(.white.opacity(0.68))
                            .lineLimit(2)
                            .multilineTextAlignment(.center)
                            .frame(maxWidth: 300)
                    }

                    if !touchLocked {
                        HStack(spacing: 12) {
                            if !isAirPlay {
                                Button {
                                    controller.togglePictureInPicture()
                                    PolarHaptics.impact(.light)
                                } label: {
                                    Label(PolarL10n.string("apple_player.returnToFullScreen", defaultValue: "Return to Full Screen"), systemImage: "pip.exit")
                                }
                                .buttonStyle(PolarPrimaryPillButtonStyle(onArtwork: true))
                            } else {
                                if controller.isUsingAVHandoff {
                                    Button {
                                        controller.returnFromAVHandoffToLibmpv()
                                        PolarHaptics.impact(.light)
                                    } label: {
                                        Label(PolarL10n.string("apple_player.playOnThisDevice", defaultValue: "Play on This Device"), systemImage: "iphone")
                                    }
                                    .buttonStyle(PolarPrimaryPillButtonStyle(onArtwork: true))
                                }
                                AirPlayRoutePicker()
                                    .frame(width: 44, height: 44)
                                    .background(Color.white.opacity(0.12), in: Circle())
                            }
                        }
                        .padding(.top, 4)
                    }
                }
                .padding(24)
            }
        }
    }

    // MARK: Polarity Controls Overlay

    /// Full edge-to-edge HUD vignette scrim (`.73 / .31 / .73`) extending behind safe areas and home indicator.
    private var controlsScrim: some View {
        LinearGradient(
            stops: [
                .init(color: Color.black.opacity(0.73), location: 0.0),
                .init(color: Color.black.opacity(0.31), location: 0.34),
                .init(color: Color.black.opacity(0.31), location: 0.66),
                .init(color: Color.black.opacity(0.73), location: 1.0),
            ],
            startPoint: .top,
            endPoint: .bottom
        )
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }

    private func transportSpacing(for width: CGFloat, compact: Bool) -> CGFloat {
        compact ? max(24, min(width * 0.09, 40)) : max(100, min(width * 0.18, 188))
    }

    /// Bare 40pt player top-bar glyph inside a >=44pt hit target (`#20 Sec 5`), tinting active toggles to accent.
    private func topBarBareGlyph(_ systemName: String, active: Bool = false, size: CGFloat = 20) -> some View {
        Image(systemName: systemName)
            .font(.polar(size, weight: .medium))
            .foregroundStyle(active ? accentColor : Color.white.opacity(0.92))
            .frame(width: 40, height: 40)
            .frame(minWidth: 44, minHeight: 44)
            .contentShape(Rectangle())
    }

    private func partyStatusDotColor(_ party: PartySnapshot) -> Color {
        if party.status == .error { return PolarColors.danger }
        if party.status == .live && !party.knocking { return PolarColors.online }
        return PolarColors.warning
    }

    private func controlsOverlay(size: CGSize, compact: Bool) -> some View {
        let transportGap = transportSpacing(for: size.width, compact: compact)
        let brightnessTrackH = min(max(size.height * 0.34, 104), 148)
        let moreActive = panel == .options || showStats || controller.sleepTimerChoice != .off
        let landscape = size.width > size.height

        return ZStack {
            VStack(spacing: 0) {
                // Top Bar (#20 Sec 5): Close, title 16pt SemiBold, bare 40pt glyphs (AirPlay, PiP, More)
                HStack(spacing: compact ? 2 : 6) {
                    Button {
                        controller.close()
                        dismiss()
                    } label: {
                        topBarBareGlyph("xmark")
                    }
                    .buttonStyle(PolarIconPressStyle())
                    .accessibilityLabel(PolarL10n.string("apple_player.a11yClosePlayer", defaultValue: "Close player"))
                    .accessibilityIdentifier("player.close")

                    VStack(alignment: .leading, spacing: 1) {
                        Text(formattedHeaderTitle)
                            .font(.polar(16, weight: .semibold))
                            .foregroundStyle(.white)
                            .lineLimit(1)
                        if let sleepRem = controller.sleepTimerRemainingSeconds, controller.sleepTimerChoice != .off {
                            Label(PlaybackTimeFormat.clock(Double(sleepRem)), systemImage: "moon.zzz.fill")
                                .font(.polar(11, weight: .semibold).monospacedDigit())
                                .foregroundStyle(accentColor)
                        }
                    }
                    .padding(.leading, 4)

                    Spacer(minLength: 8)

                    if !compact || model.watchParty.isInParty {
                        Button {
                            if model.watchParty.isInParty {
                                openPanel(.party)
                            } else {
                                openWatchPartySheet()
                            }
                        } label: {
                            if let party = model.watchParty.state {
                                HStack(spacing: 5) {
                                    Circle()
                                        .fill(partyStatusDotColor(party))
                                        .frame(width: 7, height: 7)
                                    Image(systemName: "person.2.fill")
                                        .font(.polar(16, weight: .medium))
                                    Text("\(party.members.count)")
                                        .font(.polar(12.5, weight: .bold).monospacedDigit())
                                }
                                .foregroundStyle(panel == .party ? accentColor : Color.white.opacity(0.92))
                                .padding(.horizontal, 6)
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Rectangle())
                            } else {
                                topBarBareGlyph("person.2")
                            }
                        }
                        .buttonStyle(PolarIconPressStyle())
                        .accessibilityLabel(L10n.Social.watchParty)
                    }

                    AirPlayRoutePicker()
                        .frame(width: 40, height: 40)
                        .frame(minWidth: 44, minHeight: 44)

                    if controller.isPiPSupported {
                        Button {
                            controller.togglePictureInPicture()
                        } label: {
                            topBarBareGlyph(
                                controller.isPiPActive ? "pip.exit" : "pip.enter",
                                active: controller.isPiPActive
                            )
                        }
                        .buttonStyle(PolarIconPressStyle())
                        .accessibilityLabel(
                            controller.isPiPActive
                                ? PolarL10n.string("apple_player.a11yExitPiP", defaultValue: "Exit Picture in Picture")
                                : PolarL10n.string("apple_player.pictureInPicture", defaultValue: "Picture in Picture")
                        )
                    }

                    if compact {
                        Menu {
                            Button {
                                openPanel(.options)
                            } label: {
                                Label(PolarL10n.string("apple_player.optionsAudioVideo", defaultValue: "Options & Audio/Video"), systemImage: "slider.horizontal.3")
                            }

                            Button {
                                if model.watchParty.isInParty {
                                    openPanel(.party)
                                } else {
                                    openWatchPartySheet()
                                }
                            } label: {
                                Label(
                                    model.watchParty.isInParty
                                        ? PolarL10n.string("apple_player.watchPartyChat", defaultValue: "Watch Party Chat")
                                        : L10n.Social.watchParty,
                                    systemImage: model.watchParty.isInParty ? "person.2.fill" : "person.2"
                                )
                            }

                            if PlayerSceneUtilities.isPhone {
                                Button {
                                    PlayerSceneUtilities.requestOrientation(landscape: !landscape)
                                    scheduleAutoHide()
                                } label: {
                                    Label(
                                        landscape
                                            ? PolarL10n.string("apple_player.rotateToPortrait", defaultValue: "Rotate to Portrait")
                                            : PolarL10n.string("apple_player.rotateToLandscape", defaultValue: "Rotate to Landscape"),
                                        systemImage: landscape ? "rectangle.portrait.rotate" : "rectangle.landscape.rotate"
                                    )
                                }
                            }

                            Button {
                                lockControls()
                            } label: {
                                Label(PolarL10n.string("apple_player.lockControls", defaultValue: "Lock Controls"), systemImage: "lock.open")
                            }

                            Button {
                                showStats.toggle()
                            } label: {
                                Label(
                                    showStats
                                        ? PolarL10n.string("apple_player.hideStatsForNerds", defaultValue: "Hide Stats for Nerds")
                                        : PolarL10n.string("apple_player.statsForNerds", defaultValue: "Stats for Nerds"),
                                    systemImage: "chart.bar.xaxis"
                                )
                            }
                        } label: {
                            topBarBareGlyph("ellipsis", active: moreActive)
                        }
                        .accessibilityLabel(L10n.Common.moreOptions)
                    } else {
                        if PlayerSceneUtilities.isPhone {
                            Button {
                                PlayerSceneUtilities.requestOrientation(landscape: !landscape)
                                scheduleAutoHide()
                            } label: {
                                topBarBareGlyph(
                                    landscape ? "rectangle.portrait.rotate" : "rectangle.landscape.rotate",
                                    size: 18.5
                                )
                            }
                            .buttonStyle(PolarIconPressStyle())
                            .accessibilityLabel(
                                landscape
                                    ? PolarL10n.string("apple_player.rotateToPortrait", defaultValue: "Rotate to Portrait")
                                    : PolarL10n.string("apple_player.rotateToLandscape", defaultValue: "Rotate to Landscape")
                            )
                        }

                        Button {
                            lockControls()
                        } label: {
                            topBarBareGlyph("lock.open")
                        }
                        .buttonStyle(PolarIconPressStyle())
                        .accessibilityLabel(PolarL10n.string("apple_player.lockControls", defaultValue: "Lock Controls"))

                        Button {
                            openPanel(.options)
                        } label: {
                            topBarBareGlyph("ellipsis", active: moreActive)
                        }
                        .buttonStyle(PolarIconPressStyle())
                        .accessibilityLabel(L10n.Common.moreOptions)
                    }
                }
                .padding(.horizontal, compact ? 4 : 8)
                .padding(.top, compact ? 8 : 14)

                Spacer()

                // Center Row: left brightness rail + Play 84pt bare & Skip ±10s 68pt bare (#20 Sec 5)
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
                                    didAdjustBrightness = true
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
                        .environment(\.layoutDirection, .leftToRight)
                        .padding(.leading, compact ? 4 : 8)
                    }

                    // Keep Play/Pause tappable during mid-playback buffering once loaded (#18 P0.7).
                    let centerObstructed = isResolvingSources
                        || resolveError != nil
                        || controller.errorMessage != nil
                        || (!controller.loaded && controller.buffering && !isHorizontalSeeking)
                    HStack(spacing: transportGap) {
                        SkipTransportButton(
                            direction: .back,
                            seconds: seekStep,
                            kick: backKick,
                            onlyWhenActive: false,
                            compact: compact,
                            kickOffset: compact ? 38 : 50
                        ) {
                            triggerSeek(direction: .back)
                        }

                        Button {
                            toggleLocalPlayPause()
                            PolarHaptics.impact(.light)
                            scheduleAutoHide()
                        } label: {
                            Image(systemName: controller.paused ? "play.fill" : "pause.fill")
                                .font(.system(size: compact ? 38 : 44, weight: .regular))
                                .foregroundStyle(.white.opacity(0.95))
                                .offset(x: controller.paused ? 2 : 0)
                                .shadow(color: .black.opacity(0.42), radius: 5, y: 1)
                                .frame(width: 84, height: 84)
                                .contentShape(Rectangle())
                                .contentTransition(.symbolEffect(.replace))
                        }
                        .buttonStyle(PolarIconPressStyle())
                        .accessibilityLabel(controller.paused ? L10n.Player.play : L10n.Player.pause)
                        .accessibilityIdentifier("player.playpause")

                        SkipTransportButton(
                            direction: .forward,
                            seconds: seekStep,
                            kick: forwardKick,
                            onlyWhenActive: false,
                            compact: compact,
                            kickOffset: compact ? 38 : 50
                        ) {
                            triggerSeek(direction: .forward)
                        }
                    }
                    // Keep skip backward left, play/pause center, and skip forward right under RTL.
                    .environment(\.layoutDirection, .leftToRight)
                    .opacity(centerObstructed ? 0 : 1)
                    .allowsHitTesting(!centerObstructed)
                }

                Spacer()

                // Bottom Bar: 44pt scrubber + action row (Episodes · Next · Audio & Subtitles · Speed · Sources)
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
        return HStack(spacing: 84 + transportGap * 2) {
            SkipTransportButton(
                direction: .back,
                seconds: seekStep,
                kick: backKick,
                onlyWhenActive: true,
                compact: compact,
                kickOffset: compact ? 38 : 50
            ) {
                triggerSeek(direction: .back)
            }

            SkipTransportButton(
                direction: .forward,
                seconds: seekStep,
                kick: forwardKick,
                onlyWhenActive: true,
                compact: compact,
                kickOffset: compact ? 38 : 50
            ) {
                triggerSeek(direction: .forward)
            }
        }
        .environment(\.layoutDirection, .leftToRight)
        .allowsHitTesting(false)
    }

    // MARK: Sleek Scrubber with Buffered Range, Chapters, Segments & Preview Thumbnails

    private var scrubberRow: some View {
        PlayerTimelineBar(
            clock: controller.clock,
            segments: controller.mergedSkipSegments ?? controller.skipSegments,
            chapters: controller.chapters,
            seekPreviews: controller.seekPreviews,
            showPreviews: model.settings.seekPreviews,
            step: Double(seekStep),
            timeDisplay: model.settings.timeDisplay,
            effectiveSpeed: controller.effectiveSpeed,
            isScrubbingActive: isScrubbing,
            overridePosition: isHorizontalSeeking ? swipeSeekTarget : nil,
            onTrailingTap: cycleTimeDisplay,
            onScrubBegin: { startPos in
                scrubOriginPosition = startPos
                scrubPreviewed = false
                isScrubbing = true
                hideTask?.cancel()
            },
            onScrubPreview: { target in
                if !scrubPreviewed {
                    scrubPreviewed = true
                }
                controller.seekPreview(to: target)
            },
            onScrubEnd: { target in
                scrubPreviewed = false
                controller.seek(to: target)
                model.watchParty.notifyLocalSeek(to: target)
                isScrubbing = false
                scheduleAutoHide()
            },
            onScrubCancel: {
                if scrubPreviewed {
                    scrubPreviewed = false
                    controller.seek(to: scrubOriginPosition)
                }
                isScrubbing = false
                scheduleAutoHide()
            }
        )
    }

    // MARK: Clean Borderless Bottom Action Strip (#20 Sec 5)

    private struct BottomAction: Identifiable {
        let id: String
        let icon: String
        let title: String
        let short: String
        var active = false
        let run: () -> Void
    }

    private var bottomActions: [BottomAction] {
        var list: [BottomAction] = []
        if !currentRequest.episodes.isEmpty {
            let episodesLabel = L10n.Detail.episodes
            list.append(
                BottomAction(
                    id: "episodes",
                    icon: "rectangle.stack",
                    title: episodesLabel,
                    short: episodesLabel,
                    active: panel == .episodes
                ) { openPanel(.episodes) }
            )
        }
        if let nextEp = currentRequest.nextEpisode {
            let nextLabel = PolarL10n.string("apple_player.nextShort", defaultValue: "Next")
            list.append(
                BottomAction(
                    id: "next",
                    icon: "forward.end",
                    title: nextLabel,
                    short: nextLabel
                ) { playEpisode(nextEp) }
            )
        }
        list.append(
            BottomAction(
                id: "tracks",
                icon: "captions.bubble",
                title: L10n.Settings.Section.subtitles,
                short: PolarL10n.string("apple_player.audioAndSubsShort", defaultValue: "Audio & Subs"),
                active: panel == .tracks
            ) { openPanel(.tracks) }
        )
        let formattedSpeed = formatSpeedValue(controller.speed)
        let speedLabel = abs(controller.speed - 1.0) > 0.01
            ? PolarL10n.format("apple_player.speedWithValue", defaultValue: "Speed (%1$@×)", formattedSpeed)
            : PolarL10n.string("apple_player.speedShort", defaultValue: "Speed")
        let speedShort = abs(controller.speed - 1.0) > 0.01
            ? "\(formattedSpeed)×"
            : PolarL10n.string("apple_player.speedShort", defaultValue: "Speed")
        list.append(
            BottomAction(
                id: "speed",
                icon: "gauge.with.dots.needle.67percent",
                title: speedLabel,
                short: speedShort,
                active: panel == .speed || abs(controller.speed - 1.0) > 0.01
            ) {
                if model.watchParty.isInParty {
                    showToast(
                        PolarL10n.string("apple_player.speedSyncedInWatchParty", defaultValue: "Playback speed is synced in Watch Party")
                    )
                } else {
                    openPanel(.speed)
                }
            }
        )
        let sourcesLabel = L10n.Player.sources
        list.append(
            BottomAction(
                id: "sources",
                icon: "square.stack.3d.up",
                title: sourcesLabel,
                short: sourcesLabel
            ) {
                hideTask?.cancel()
                switchSourceRequest = makeSourceSwitchRequest()
            }
        )
        return list
    }

    private var bottomActionRow: some View {
        let actions = bottomActions
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 28) {
                ForEach(actions) { inlineAction($0, title: $0.title) }
            }
            .frame(maxWidth: .infinity)
            HStack(spacing: 18) {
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
                    .font(.polar(17, weight: .medium))
                Text(title)
                    .font(.polar(14, weight: action.active ? .semibold : .medium))
                    .contentTransition(.numericText())
            }
            .foregroundStyle(action.active ? accentColor : .white.opacity(0.92))
            .fixedSize()
            .frame(height: 38)
            .padding(.vertical, 3)
            .contentShape(Rectangle())
        }
        .buttonStyle(PlayerActionPressStyle())
        .accessibilityLabel(action.title)
    }

    private func stackedAction(_ action: BottomAction) -> some View {
        Button(action: action.run) {
            VStack(spacing: 4) {
                Image(systemName: action.icon)
                    .font(.polar(17, weight: .medium))
                    .frame(height: 20)
                Text(action.short)
                    .font(.polar(11, weight: action.active ? .semibold : .medium))
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                    .contentTransition(.numericText())
            }
            .foregroundStyle(action.active ? accentColor : .white.opacity(0.92))
            .frame(maxWidth: .infinity, minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(PlayerActionPressStyle())
        .accessibilityLabel(action.title)
    }

    // MARK: Watch Party Chat, Reactions & Sync HUD

    private var currentPartyMedia: PartyMediaInfo {
        let label = currentRequest.subtitle.map { "\($0) · \(currentRequest.card.name)" } ?? currentRequest.card.name
        let sharedURL = currentRequest.source.addon == "Watch Party" && !currentRequest.source.url.isEmpty
            ? currentRequest.source.url
            : nil
        return PartyMediaInfo(
            kind: currentRequest.card.kind,
            metaId: currentRequest.card.id,
            videoId: currentRequest.videoId,
            label: label,
            releaseHint: currentRequest.source.text.split(separator: "\n").first.map(String.init),
            url: sharedURL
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
                            Label(
                                PolarL10n.string("apple_player.waitingForEveryone", defaultValue: "Waiting for everyone…"),
                                systemImage: "hourglass"
                            )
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
                                Label(
                                    PolarL10n.format("apple_player.behindSyncPill", defaultValue: "%1$llds behind · Sync", Int64(behind)),
                                    systemImage: "arrow.triangle.2.circlepath"
                                )
                                    .font(.polar(12, weight: .semibold))
                                    .foregroundStyle(.white)
                            }
                            .buttonStyle(PolarGlassButtonStyle(onArtwork: true))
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
                                Text(
                                    note.system
                                        ? note.text
                                        : "\(note.authorName ?? PolarL10n.string("apple_player.someone", defaultValue: "Someone")) \(note.text)"
                                )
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

    private func resetScrobbleTracking() {
        hasScrobbledStart = false
        hasScrobbledStop = false
    }

    private func scrobble(action: ScrobbleEventKind, forceComplete: Bool = false) {
        let autoScrobble = UserDefaults.standard.object(forKey: "polarity.prefs.autoScrobble") as? Bool ?? true
        guard autoScrobble else { return }
        guard let client = model.client else { return }
        guard !currentRequest.card.id.hasPrefix("local:") else { return }
        switch action {
        case .start:
            guard controller.loaded, controller.duration > 0, !controller.paused else { return }
            hasScrobbledStart = true
            hasScrobbledStop = false
        case .pause:
            guard hasScrobbledStart, !hasScrobbledStop else { return }
        case .stop:
            guard hasScrobbledStart, !hasScrobbledStop else { return }
            hasScrobbledStop = true
        }
        let pct: Double
        if forceComplete {
            pct = 100.0
        } else if controller.duration > 0 {
            pct = min(max((controller.position / controller.duration) * 100.0, 0), 100)
        } else {
            pct = 0
        }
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
                            Label(
                                PolarL10n.format("apple_player.sleepingInSeconds", defaultValue: "Sleeping in %1$llds", Int64(rem)),
                                systemImage: "moon.zzz.fill"
                            )
                                .font(.polar(13, weight: .semibold).monospacedDigit())
                                .foregroundStyle(.white)
                            Button {
                                controller.extendSleepTimer()
                            } label: {
                                Text(PolarL10n.string("apple_player.extendSleep15m", defaultValue: "+15m"))
                                    .font(.polar(12.5, weight: .bold))
                                    .foregroundStyle(.black)
                                    .padding(.horizontal, 12)
                                    .frame(minHeight: 32)
                                    .background(Color.white, in: Capsule())
                                    .frame(minWidth: 44, minHeight: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .padding(.vertical, -6)

                            Button {
                                controller.cancelSleepTimer()
                            } label: {
                                Text(L10n.Common.cancel)
                                    .font(.polar(12.5, weight: .semibold))
                                    .foregroundStyle(.white)
                                    .padding(.horizontal, 12)
                                    .frame(minHeight: 32)
                                    .background(Color.white.opacity(0.18), in: Capsule())
                                    .frame(minWidth: 44, minHeight: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .padding(.vertical, -6)
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)
                        .polarGlass(in: Capsule(), onArtwork: true)
                    }

                    if showingRatingPrompt, !touchLocked, !showingEpisodesOverlay {
                        ratingPromptCard
                            .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
                    } else if let skip = controller.activeSkip, !touchLocked, !showingEpisodesOverlay {
                        Button {
                            controller.skipActiveSegment()
                            model.watchParty.notifyLocalSeek(to: skip.endSeconds + 0.05)
                            PolarHaptics.impact(.light)
                        } label: {
                            Label(skip.kind.localizedLabel, systemImage: "forward.end.fill")
                        }
                        .buttonStyle(PolarPrimaryPillButtonStyle(onArtwork: true))
                        .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
                    } else if let remaining = controller.upNextRemaining,
                              let nextEp = currentRequest.nextEpisode,
                              !isInPostCredits,
                              !touchLocked,
                              !showingEpisodesOverlay {
                        VStack(alignment: .leading, spacing: 8) {
                            Text(
                                PolarL10n.format(
                                    "apple_player.upNextBanner",
                                    defaultValue: "%1$@ · %2$llds",
                                    L10n.Player.upNext,
                                    Int64(remaining)
                                )
                            )
                                .font(.polar(.caption2, weight: .bold).monospacedDigit())
                                .textCase(PolarL10n.isArabicScriptActive ? nil : .uppercase)
                                .tracking(PolarL10n.isArabicScriptActive ? 0 : 0.8)
                                .foregroundStyle(.white.opacity(0.7))
                            Text("\(L10n.Media.seasonEpisode(season: Int(nextEp.season), episode: Int(nextEp.episode))) · \(nextEp.title)")
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(.white)
                                .lineLimit(1)
                            HStack(spacing: 8) {
                                Button(PolarL10n.string("apple_player.playNext", defaultValue: "Play Next")) {
                                    controller.cancelUpNext()
                                    autoAdvancedInRow = 0
                                    autoAdvance(to: nextEp, fromCredits: true)
                                }
                                .buttonStyle(PolarPrimaryPillButtonStyle(onArtwork: true))
                                Button(L10n.Common.cancel) {
                                    controller.cancelUpNext()
                                }
                                .buttonStyle(PolarGlassButtonStyle(onArtwork: true))
                            }
                        }
                        .padding(14)
                        .polarGlass(in: RoundedRectangle(cornerRadius: 16, style: .continuous), onArtwork: true)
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
                Label(
                    PolarL10n.format("apple_player.rateTitle", defaultValue: "Rate %1$@", currentRequest.card.name),
                    systemImage: "star.fill"
                )
                    .font(.polar(14, weight: .semibold))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Spacer(minLength: 8)
                Button {
                    dismissRatingPrompt()
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(13, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.75))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(-10)
                .accessibilityLabel(PolarL10n.string("apple_player.a11yDismissRating", defaultValue: "Dismiss rating prompt"))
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
                    .accessibilityLabel(
                        PolarL10n.format("apple_player.a11yRateScoreOutOfTen", defaultValue: "Rate %1$lld out of 10", Int64(score))
                    )
                }
            }
        }
        .padding(14)
        .polarGlass(in: RoundedRectangle(cornerRadius: 16, style: .continuous), onArtwork: true)
    }

    @discardableResult
    private func maybeShowPostWatchRating(pendingNextEpisode: Episode? = nil, fromCredits: Bool = false) -> Bool {
        let askRating = UserDefaults.standard.bool(forKey: "polarity.prefs.askRating")
        guard askRating,
              model.trackers.contains(where: \.linked),
              !currentRequest.card.id.hasPrefix("local:"),
              !ratedVideoIds.contains(currentRequest.videoId)
        else { return false }
        ratedVideoIds.insert(currentRequest.videoId)
        // Pause/defer Up Next countdown while the viewer is answering the rating prompt (#18 P1.7).
        if let pendingNextEpisode {
            deferredUpNextEpisode = pendingNextEpisode
            deferredUpNextFromCredits = fromCredits
            controller.cancelUpNext()
        } else if let nextEp = currentRequest.nextEpisode,
                  model.settings.autoplayNext,
                  controller.sleepTimerChoice != .endOfEpisode,
                  !controller.sleepTimerEnded,
                  (controller.upNextRemaining != nil || controller.ended) {
            deferredUpNextEpisode = nextEp
            deferredUpNextFromCredits = true
            controller.cancelUpNext()
        }
        if reduceMotion {
            showingRatingPrompt = true
        } else {
            withAnimation(.easeOut(duration: 0.22)) { showingRatingPrompt = true }
        }
        return true
    }

    private func dismissRatingPrompt() {
        showingRatingPrompt = false
        resumeDeferredUpNextIfNeeded()
    }

    private func resumeDeferredUpNextIfNeeded() {
        guard let nextEp = deferredUpNextEpisode else { return }
        let fromCredits = deferredUpNextFromCredits
        deferredUpNextEpisode = nil
        deferredUpNextFromCredits = false
        guard nextEp.id == currentRequest.nextEpisode?.id,
              controller.sleepTimerChoice != .endOfEpisode,
              !controller.sleepTimerEnded
        else { return }
        autoAdvance(to: nextEp, fromCredits: fromCredits)
    }

    private func submitPostWatchRating(_ score: UInt8) {
        showingRatingPrompt = false
        PolarHaptics.impact(.light)
        let client = model.client
        let kind = currentRequest.card.kind
        let metaId = currentRequest.card.id
        if let client {
            Task { @MainActor in
                let count = await client.trackersRate(kind: kind, metaId: metaId, score10: score)
                if count > 0 {
                    showToast(
                        PolarL10n.format("apple_player.ratedScoreOutOfTen", defaultValue: "Rated %1$lld/10", Int64(score))
                    )
                }
            }
        }
        resumeDeferredUpNextIfNeeded()
    }

    private var bufferingOverlay: some View {
        let showStallActions = controller.isStalled && !isResolvingSources && !touchLocked
        let statusText: String? = isResolvingSources
            ? resolveStatus
            : (controller.isStalled ? PolarL10n.string("apple_player.streamStalled", defaultValue: "Stream stalled") : controller.failoverStatus)

        return VStack(spacing: 12) {
            if !controller.loaded || !showControls {
                ProgressView()
                    .progressViewStyle(.circular)
                    .tint(.white)
                    .scaleEffect(1.3)
                    .frame(width: 56, height: 56)
                    .background(Color.black.opacity(0.46), in: Circle())
                    .overlay(Circle().strokeBorder(Color.white.opacity(0.08), lineWidth: 0.75))
            }

            if let statusText, !statusText.isEmpty {
                Text(statusText)
                    .font(.polar(13, weight: .medium))
                    .foregroundStyle(.white.opacity(0.84))
                    .shadow(color: .black.opacity(0.55), radius: 3, y: 1)
            }

            if showStallActions {
                HStack(spacing: 10) {
                    if controller.hasFallbackCandidates {
                        Button(PolarL10n.string("apple_player.tryNextSource", defaultValue: "Try Next Source")) {
                            _ = controller.switchToNextCandidate()
                            PolarHaptics.impact(.light)
                        }
                        .buttonStyle(PolarPrimaryPillButtonStyle(onArtwork: true))
                    }
                    Button(PolarL10n.string("apple_player.switchSource", defaultValue: "Switch Source")) {
                        hideTask?.cancel()
                        switchSourceRequest = makeSourceSwitchRequest()
                    }
                    .buttonStyle(PolarGlassButtonStyle(onArtwork: true))
                }
                .padding(.top, 2)
            }
        }
        .padding(.top, (controller.loaded && showControls && showStallActions) ? 148 : 0)
        .allowsHitTesting(showStallActions)
        .accessibilityLabel(statusText ?? PolarL10n.string("apple_player.a11yLoadingVideo", defaultValue: "Loading video"))
    }

    private func buildRedactedErrorReport(isResolveError: Bool) -> String {
        let base = controller.redactedErrorReport()
        if isResolveError, let resolveError {
            let safeResolve = SourceRedactor.maskText(CoreDiagnostics.redact(resolveError))
            return CoreDiagnostics.redact("\(base)\nResolve Error: \(safeResolve)")
        }
        return base
    }

    private func dismissPlayerForShellModal() {
        partySwitchTask?.cancel()
        partySwitchTask = nil
        playbackLimitTask?.cancel()
        resolveTask?.cancel()
        controller.close()
        dismiss()
    }

    private func closeAndOpenSettings(route: String? = nil) {
        partySwitchTask?.cancel()
        partySwitchTask = nil
        playbackLimitTask?.cancel()
        resolveTask?.cancel()
        controller.close()
        dismiss()
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(350))
            if let route {
                model.pendingSettingsRoute = route
            }
            model.showingSettings = true
        }
    }

    private func errorOverlay(_ message: String, isResolveError: Bool = false) -> some View {
        let safeMessage = SourceRedactor.maskText(CoreDiagnostics.redact(message))
        let heading: String = {
            guard isResolveError else {
                return PolarL10n.string("apple_player.playbackProblem", defaultValue: "Playback Problem")
            }
            switch resolveErrorKind {
            case .viewingLimit:
                return PolarL10n.string("apple_player.viewingLimit", defaultValue: "Viewing Limit")
            case .noAddons:
                return PolarL10n.string("apple_player.noStreamingAddonsTitle", defaultValue: "No Streaming Add-ons")
            case .allFiltered:
                return PolarL10n.string("apple_player.sourcesHidden", defaultValue: "Sources Hidden")
            case .generic:
                return PolarL10n.string("apple_player.playbackProblem", defaultValue: "Playback Problem")
            }
        }()

        return VStack(spacing: 14) {
            Image(systemName: resolveErrorKind == .viewingLimit && isResolveError ? "hand.raised.fill" : "exclamationmark.triangle.fill")
                .font(.polar(.largeTitle))
                .foregroundStyle(PolarColors.warning)
            Text(heading)
                .font(.polar(.headline))
                .foregroundStyle(.white)
            Text(safeMessage)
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

            Button {
                UIPasteboard.general.string = buildRedactedErrorReport(isResolveError: isResolveError)
                copiedErrorDetails = true
                PolarHaptics.selection()
                Task { @MainActor in
                    try? await Task.sleep(for: .seconds(2))
                    copiedErrorDetails = false
                }
            } label: {
                Label(
                    copiedErrorDetails
                        ? PolarL10n.string("apple_player.copiedDetails", defaultValue: "Copied Details")
                        : PolarL10n.string("apple_player.copyDetails", defaultValue: "Copy Details"),
                    systemImage: copiedErrorDetails ? "checkmark" : "doc.on.doc"
                )
                    .font(.polar(12.5, weight: .semibold))
                    .foregroundStyle(.white.opacity(0.78))
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
        .padding(22)
        .polarGlass(in: RoundedRectangle(cornerRadius: 18, style: .continuous), onArtwork: true)
    }

    @ViewBuilder
    private func errorActionButtons(isResolveError: Bool) -> some View {
        if isResolveError && resolveErrorKind == .viewingLimit {
            Button(L10n.Common.close) {
                resolveTask?.cancel()
                controller.close()
                dismiss()
            }
            .buttonStyle(PolarPrimaryPillButtonStyle(onArtwork: true))
            Button(PolarL10n.string("apple_player.sourceSettings", defaultValue: "Source Settings")) {
                closeAndOpenSettings()
            }
            .buttonStyle(PolarGlassButtonStyle(onArtwork: true))
        } else if isResolveError && resolveErrorKind == .noAddons {
            Button(PolarL10n.string("apple_player.manageAddons", defaultValue: "Manage Add-ons")) {
                closeAndOpenSettings()
            }
            .buttonStyle(PolarPrimaryPillButtonStyle(onArtwork: true))
            Button(PolarL10n.string("apple_player.tryAgain", defaultValue: "Try Again")) {
                let req = pendingResolveRequest ?? makeSourceSwitchRequest(autoStart: true)
                resolveAndStart(req, preferredBingeGroup: nil, fresh: true)
            }
            .buttonStyle(PolarGlassButtonStyle(onArtwork: true))
            Button(L10n.Common.close) {
                resolveTask?.cancel()
                controller.close()
                dismiss()
            }
            .buttonStyle(PolarGlassButtonStyle(onArtwork: true))
        } else if isResolveError && resolveErrorKind == .allFiltered {
            Button(PolarL10n.string("apple_player.sourceSettings", defaultValue: "Source Settings")) {
                closeAndOpenSettings()
            }
            .buttonStyle(PolarPrimaryPillButtonStyle(onArtwork: true))
            Button(PolarL10n.string("apple_player.chooseSource", defaultValue: "Choose Source")) {
                openPendingOrCurrentSourcePicker(isResolveError: true)
            }
            .buttonStyle(PolarGlassButtonStyle(onArtwork: true))
            Button(L10n.Common.close) {
                resolveTask?.cancel()
                controller.close()
                dismiss()
            }
            .buttonStyle(PolarGlassButtonStyle(onArtwork: true))
        } else {
            Button(isResolveError ? PolarL10n.string("apple_player.tryAgain", defaultValue: "Try Again") : L10n.Common.retry) {
                if isResolveError {
                    let req = pendingResolveRequest ?? makeSourceSwitchRequest(autoStart: true)
                    resolveAndStart(req, preferredBingeGroup: nil, fresh: true)
                } else {
                    controller.retryCurrentSource()
                }
            }
            .buttonStyle(PolarPrimaryPillButtonStyle(onArtwork: true))
            Button(
                isResolveError
                    ? PolarL10n.string("apple_player.chooseSource", defaultValue: "Choose Source")
                    : PolarL10n.string("apple_player.switchSource", defaultValue: "Switch Source")
            ) {
                openPendingOrCurrentSourcePicker(isResolveError: isResolveError)
            }
            .buttonStyle(PolarGlassButtonStyle(onArtwork: true))
            Button(L10n.Common.close) {
                resolveTask?.cancel()
                controller.close()
                dismiss()
            }
            .buttonStyle(PolarGlassButtonStyle(onArtwork: true))
        }
    }

    private func openPendingOrCurrentSourcePicker(isResolveError: Bool) {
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
                autoStart: false,
                fillerEpisodeIDs: pending.fillerEpisodeIDs.isEmpty ? currentRequest.fillerEpisodeIDs : pending.fillerEpisodeIDs
            )
        } else {
            switchSourceRequest = makeSourceSwitchRequest()
        }
    }

    /// Clean locked screen (`TouchLock.tsx`): video stays unobstructed; a tap reveals Unlock for 4 seconds.
    /// Requires double-tap or hold on the pill so accidental brush taps never unlock playback (#18 P2.6).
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
                        VStack(alignment: .trailing, spacing: 5) {
                            HStack(spacing: 8) {
                                Image(systemName: "lock.fill")
                                    .font(.polar(14, weight: .semibold))
                                    .foregroundStyle(accentColor)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(PolarL10n.string("apple_player.unlock", defaultValue: "Unlock"))
                                        .font(.polar(14, weight: .semibold))
                                        .foregroundStyle(.white)
                                    Text(
                                        unlockHintNudged
                                            ? PolarL10n.string("apple_player.tapAgainOrHoldToUnlock", defaultValue: "Tap again or hold to unlock")
                                            : PolarL10n.string("apple_player.doubleTapOrHold", defaultValue: "Double-tap or hold")
                                    )
                                        .font(.polar(11, weight: .medium))
                                        .foregroundStyle(.white.opacity(0.76))
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 9)
                            .frame(minHeight: 44)
                            .polarGlass(in: Capsule(), onArtwork: true)
                            .contentShape(Capsule())
                            .onTapGesture(count: 2) {
                                unlockControls()
                            }
                            .onTapGesture(count: 1) {
                                unlockHintNudged = true
                                PolarHaptics.selection()
                                revealUnlockChip()
                            }
                            .onLongPressGesture(minimumDuration: 0.45) {
                                unlockControls()
                            }
                            .accessibilityElement(children: .combine)
                            .accessibilityAddTraits(.isButton)
                            .accessibilityLabel(PolarL10n.string("apple_player.a11yUnlockControls", defaultValue: "Unlock player controls"))
                            .accessibilityHint(
                                PolarL10n.string("apple_player.a11yUnlockControlsHint", defaultValue: "Double tap or press and hold to unlock")
                            )
                            .accessibilityAction {
                                unlockControls()
                            }
                        }
                        .padding(PolarSpacing.md)
                    }
                    Spacer()
                }
                .transition(.opacity)
            }
        }
        .accessibilityLabel(PolarL10n.string("apple_player.a11yScreenLocked", defaultValue: "Screen locked"))
    }

    private var sleepEndedOverlay: some View {
        ZStack {
            Rectangle().fill(.ultraThinMaterial).overlay(Color.black.opacity(0.82)).ignoresSafeArea()
            VStack(spacing: 18) {
                Image(systemName: "moon.zzz.fill")
                    .font(.polar(36))
                    .foregroundStyle(.white.opacity(0.9))
                Text(PolarL10n.string("apple_player.sleepTimerEnded", defaultValue: "Sleep Timer Ended"))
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
            Text(PolarL10n.string("apple_player.resumeWatching", defaultValue: "Resume Watching"))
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
            Text(PolarL10n.string("apple_player.exit", defaultValue: "Exit"))
                .font(.polar(16, weight: .semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 22)
                .frame(height: 46)
                .background(Color.white.opacity(0.16), in: Capsule())
        }
        .buttonStyle(.plain)
    }

    // MARK: Helpers

    private func applyPlayerPreferences(isAnime: Bool) {
        var prefs = model.settings.playerPreferences(isAnime: isAnime)
        prefs.seekStep = seekStep
        prefs.seekPreviews = model.settings.seekPreviews
        prefs.subtitleDelay = UserDefaults.standard.double(forKey: "polarity.prefs.subtitleDelay")
        controller.preferences = prefs
    }

    private func restoreKeyboardFocus() {
        Task { @MainActor in
            playerKeyboardFocused = true
        }
    }

    private func toggleLocalPlayPause() {
        controller.togglePause()
        model.watchParty.notifyLocalPlayPause()
    }

    private func toggleZoomFill() {
        let fill = !controller.tune.zoomFill
        var next = controller.tune
        next.zoomFill = fill
        next.aspectMode = fill ? .fill : .fit
        controller.applyTune(next)
        PolarHaptics.impact(.light)
        showToast(
            fill
                ? PolarL10n.string("apple_player.zoomToFill", defaultValue: "Zoom to Fill")
                : PolarL10n.string("apple_player.fitToScreen", defaultValue: "Fit to Screen")
        )
    }

    private func stepPlaybackSpeed(delta: Int) {
        if model.watchParty.isInParty {
            showToast(
                PolarL10n.string("apple_player.speedSyncedInWatchParty", defaultValue: "Playback speed is synced in Watch Party")
            )
            return
        }
        let steps = Self.speedSteps
        let nearestIdx = steps.enumerated().min(by: { abs($0.element - controller.speed) < abs($1.element - controller.speed) })?.offset ?? 3
        let nextIdx = min(max(nearestIdx + delta, 0), steps.count - 1)
        let target = steps[nextIdx]
        controller.setSpeed(target)
        PolarHaptics.selection()
        showToast(PolarL10n.format("apple_player.speedToast", defaultValue: "Speed %1$@×", formatSpeedValue(target)))
    }

    private func formatSpeedValue(_ value: Double) -> String {
        if abs(value.rounded() - value) < 0.005 {
            return "\(Int(value.rounded()))"
        }
        if abs((value * 10).rounded() - value * 10) < 0.05 {
            return String(format: "%.1f", value)
        }
        return String(format: "%.2f", value)
    }

    private func openWatchPartySheet() {
        if panel != nil {
            panel = nil
        }
        hideTask?.cancel()
        partySheetPosition = controller.clock.position
        activeSheet = .party
    }

    private func lockControls() {
        cancelPendingSideTap()
        hideTask?.cancel()
        panel = nil
        touchLocked = true
        showControls = false
        unlockHintNudged = false
        PolarHaptics.impact(.light)
        revealUnlockChip()
    }

    private func unlockControls() {
        lockChipTask?.cancel()
        touchLocked = false
        showUnlockChip = false
        unlockHintNudged = false
        showControls = true
        PolarHaptics.impact(.light)
        scheduleAutoHide()
        restoreKeyboardFocus()
    }

    private func revealUnlockChip() {
        lockChipTask?.cancel()
        if reduceMotion {
            showUnlockChip = true
        } else {
            withAnimation(.easeOut(duration: 0.18)) { showUnlockChip = true }
        }
        lockChipTask = Task { @MainActor in
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled else { return }
            unlockHintNudged = false
            if reduceMotion {
                showUnlockChip = false
            } else {
                withAnimation(.easeOut(duration: 0.25)) { showUnlockChip = false }
            }
        }
    }

    private func showToast(_ text: String) {
        let safeText = SourceRedactor.maskText(CoreDiagnostics.redact(text))
        toastTask?.cancel()
        if reduceMotion {
            toastMessage = safeText
        } else {
            withAnimation(.easeOut(duration: 0.16)) { toastMessage = safeText }
        }
        toastTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(1800))
            guard !Task.isCancelled else { return }
            if reduceMotion {
                toastMessage = nil
            } else {
                withAnimation(.easeOut(duration: 0.2)) { toastMessage = nil }
            }
        }
    }

    private func openPanel(_ next: PlayerPanel) {
        cancelPendingSideTap()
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
        restoreKeyboardFocus()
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
        let secs = max(model.settings.controlsHideSecs, 1)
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
        if controller.prefersHardwareVolumeSwipe {
            let next = min(1.0, max(0.0, controller.systemVolume + delta / 100.0))
            controller.setSystemVolume(next)
            showLevelHud(DragHud(kind: .volume, fraction: next))
            releaseLevelHud()
        } else {
            let maxVol = controller.maxSoftwareVolume
            let next = min(maxVol, max(0, controller.volume + delta))
            controller.setVolume(next)
            showLevelHud(DragHud(kind: .volume, fraction: next / maxVol))
            releaseLevelHud()
        }
    }

    private func toggleMute() {
        if controller.prefersHardwareVolumeSwipe {
            let current = controller.systemVolume
            if current > 0.01 {
                mutedBeforeToggle = current
                controller.setSystemVolume(0)
                showLevelHud(DragHud(kind: .volume, fraction: 0))
                releaseLevelHud()
            } else {
                let restored = min(max(mutedBeforeToggle ?? 0.5, 0.05), 1.0)
                controller.setSystemVolume(restored)
                mutedBeforeToggle = nil
                showLevelHud(DragHud(kind: .volume, fraction: restored))
                releaseLevelHud()
            }
        } else if controller.volume > 0 {
            mutedBeforeToggle = controller.volume
            controller.setVolume(0)
            showLevelHud(DragHud(kind: .volume, fraction: 0))
            releaseLevelHud()
        } else {
            let restored = mutedBeforeToggle ?? 100
            controller.setVolume(restored)
            mutedBeforeToggle = nil
            let maxVol = controller.maxSoftwareVolume
            showLevelHud(DragHud(kind: .volume, fraction: min(1, restored / maxVol)))
            releaseLevelHud()
        }
    }

    private var hasBlockingControllerOverlay: Bool {
        activeSheet != nil
            || switchSourceRequest != nil
            || askingStillWatching
            || controller.sleepTimerEnded
            || showingRatingPrompt
            || pendingPartyLinkConfirm != nil
            || pendingPartySwitchCode != nil
            || (activeSheet == nil && model.watchParty.exitNotice != nil)
    }

    private func handleExternalAction(_ action: GameControllerMonitor.Action) {
        if touchLocked {
            revealUnlockChip()
            return
        }
        if action == .close {
            if activeSheet != nil {
                activeSheet = nil
                return
            }
            if switchSourceRequest != nil {
                switchSourceRequest = nil
                return
            }
            if askingStillWatching {
                askingStillWatching = false
                pendingAdvance = nil
                pendingAdvanceFromCredits = false
                controller.setPaused(false)
                return
            }
            if controller.sleepTimerEnded {
                controller.dismissSleepTimerEnded(resume: true)
                return
            }
            if showingRatingPrompt {
                dismissRatingPrompt()
                return
            }
            if panel != nil {
                closePanel()
                return
            }
            controller.close()
            dismiss()
            return
        }
        guard !hasBlockingControllerOverlay, panel == nil else { return }
        switch action {
        case .togglePause:
            toggleLocalPlayPause()
        case .seekBackward:
            triggerSeek(direction: .back)
        case .seekForward:
            triggerSeek(direction: .forward)
        case .volumeUp:
            stepVolume(by: 10)
        case .volumeDown:
            stepVolume(by: -10)
        case .close:
            break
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
            autoStart: autoStart,
            fillerEpisodeIDs: currentRequest.fillerEpisodeIDs
        )
    }

    private func cancelTransientGestures() {
        cancelPendingSideTap()
        if holdingFastSpeed {
            holdingFastSpeed = false
            controller.setTemporarySpeed(nil)
        }
        let endedAxis = panAxis
        panAxis = nil
        dragStartValue = nil
        if endedAxis == .seek || isHorizontalSeeking {
            let resumeAfter = swipeSeekWasPlaying
            let hadPreview = swipeSeekPreviewed
            swipeSeekWasPlaying = false
            swipeSeekPreviewed = false
            isHorizontalSeeking = false
            swipeSeekAtEdge = false
            swipeSeekFadeTask?.cancel()
            showSwipeSeekHud = false
            if hadPreview {
                controller.seek(to: swipeSeekOrigin)
            }
            if resumeAfter && scenePhase == .active {
                controller.setPaused(false)
            }
        } else if endedAxis != nil {
            releaseLevelHud()
        }
        if isScrubbing {
            if scrubPreviewed {
                scrubPreviewed = false
                controller.seek(to: scrubOriginPosition)
            }
            isScrubbing = false
            scheduleAutoHide()
        }
        if isDraggingBrightnessRail {
            isDraggingBrightnessRail = false
            releaseLevelHud()
        }
    }

    private func openEpisodeSources(_ ep: Episode, saveCurrentProgress: Bool = true) {
        hideTask?.cancel()
        switchSourceIsPartyFollow = false
        if !currentRequest.source.url.isEmpty {
            if saveCurrentProgress && completedVideoId != currentRequest.videoId {
                controller.saveProgressNow(flush: true)
            }
            controller.setPaused(true)
        }
        let savedResume = model.progressForVideo(metaId: currentRequest.card.id, videoId: ep.id)
        switchSourceRequest = SourceSheetRequest(
            card: currentRequest.card,
            videoId: ep.id,
            subtitle: "\(L10n.Media.seasonEpisode(season: Int(ep.season), episode: Int(ep.episode))) · \(ep.title)",
            season: ep.season,
            episode: ep.episode,
            episodeTitle: ep.title,
            resumeAt: savedResume,
            runtimeSec: controller.duration > 0 ? controller.duration : currentRequest.runtimeSec,
            episodes: currentRequest.episodes,
            isAnime: currentRequest.isAnime,
            autoStart: false,
            fillerEpisodeIDs: currentRequest.fillerEpisodeIDs
        )
    }

    /// Plays `ep`, honoring Settings → Sources → Auto-Pick directly inside the player when enabled (#18 P1.7).
    private func playEpisode(_ ep: Episode) {
        autoAdvancedInRow = 0
        guard model.settings.autoPickSource else {
            openEpisodeSources(ep)
            return
        }
        let activeStreamJson = (controller.activeSource ?? currentRequest.source).streamJson
        let bingeGroup = SourceAutoPickPlanner.extractBingeGroup(from: activeStreamJson)
        let expectedRuntime = controller.duration > 0 ? controller.duration : currentRequest.runtimeSec

        if !currentRequest.source.url.isEmpty {
            controller.saveProgressNow(flush: true)
            scrobble(action: .stop)
        }

        let savedResume = model.progressForVideo(metaId: currentRequest.card.id, videoId: ep.id)
        let nextReq = SourceSheetRequest(
            card: currentRequest.card,
            videoId: ep.id,
            subtitle: "\(L10n.Media.seasonEpisode(season: Int(ep.season), episode: Int(ep.episode))) · \(ep.title)",
            season: ep.season,
            episode: ep.episode,
            episodeTitle: ep.title,
            resumeAt: savedResume,
            runtimeSec: expectedRuntime,
            episodes: currentRequest.episodes,
            isAnime: currentRequest.isAnime,
            autoStart: true,
            fillerEpisodeIDs: currentRequest.fillerEpisodeIDs
        )
        resolveAndStart(nextReq, preferredBingeGroup: bingeGroup, fresh: true)
    }

    // MARK: Watch Party Auto-Follow, Link Trust Confirmation & Deep-Link Handling

    private func handlePendingPartyCodeIfNeeded() {
        guard let rawCode = model.pendingPartyCode, !rawCode.isEmpty else { return }
        let normalized = normalizePartyCode(input: rawCode)
        guard !normalized.isEmpty else {
            model.pendingPartyCode = nil
            return
        }
        if let active = model.watchParty.state {
            model.pendingPartyCode = nil
            if normalizePartyCode(input: active.code) == normalized {
                openPanel(.party)
            } else {
                pendingPartySwitchCode = normalized
            }
        } else {
            openWatchPartySheet()
        }
    }

    private func handleWatchPartyRoomMediaChange() {
        guard let pb = model.watchParty.latestMediaChangePlayback,
              let party = model.watchParty.state,
              !party.knocking
        else { return }
        if let pending = pendingPartyLinkConfirm, pending.playback.media.videoId != pb.media.videoId {
            pendingPartyLinkConfirm = nil
        }
        guard activeSheet == nil, switchSourceRequest == nil else { return }
        guard pb.by != party.me else { return }
        let media = pb.media
        let mediaKey = "\(media.videoId)|\(media.url ?? "")"
        let alreadyOnMedia = media.videoId == currentRequest.videoId
            && (media.url == nil || media.url == currentRequest.source.url)
        guard !alreadyOnMedia, lastHandledPartyMediaKey != mediaKey else { return }
        lastHandledPartyMediaKey = mediaKey
        if media.url == nil, let label = media.label, !label.isEmpty {
            showToast(PolarL10n.format("apple_player.followingParty", defaultValue: "Following party: %1$@", label))
        }
        handlePartyPlaybackRequest(pb)
    }

    private func handlePartyPlaybackRequest(_ pb: PartyPlaybackInfo) {
        let media = pb.media
        if let directURL = media.url?.trimmingCharacters(in: .whitespacesAndNewlines), !directURL.isEmpty {
            let checked = checkPartyLink(input: directURL)
            guard checked.ok else {
                resolveErrorKind = .generic
                resolveError = checked.urlOrReason
                return
            }
            let trustKey = "\(media.videoId)|\(checked.urlOrReason)"
            let isFromPeer = pb.by != model.watchParty.state?.me
            if isFromPeer && !confirmedPartyLinkKeys.contains(trustKey) {
                let senderName = model.watchParty.state?.members.first(where: { $0.id == pb.by })?.name
                pendingPartyLinkConfirm = PendingPartyLinkConfirm(
                    playback: pb,
                    validatedURL: checked.urlOrReason,
                    senderName: senderName
                )
                return
            }
        }
        partySwitchTask?.cancel()
        partySwitchTask = Task { @MainActor in
            await switchToPartyPlayback(pb, linkConfirmed: true)
        }
    }

    private func confirmAndPlayPartyLink(_ confirm: PendingPartyLinkConfirm) {
        let trustKey = "\(confirm.playback.media.videoId)|\(confirm.validatedURL)"
        confirmedPartyLinkKeys.insert(trustKey)
        partySwitchTask?.cancel()
        partySwitchTask = Task { @MainActor in
            await switchToPartyPlayback(confirm.playback, linkConfirmed: true)
        }
    }

    private static func isAnimeMedia(kind: String, id: String, genres: [String] = []) -> Bool {
        if kind.caseInsensitiveCompare("anime") == .orderedSame { return true }
        let lower = id.lowercased()
        if lower.hasPrefix("anime:") || lower.hasPrefix("kitsu:") || lower.hasPrefix("mal:") || lower.hasPrefix("anilist:") {
            return true
        }
        return genres.contains { $0.caseInsensitiveCompare("Anime") == .orderedSame }
    }

    /// Transitions the existing `PlayerView` in-place to the Watch Party room's active stream (`APPLE-8`)
    /// so tapping "Watch Current Stream" inside the player never stacks a second live player.
    private func switchToPartyPlayback(_ pb: PartyPlaybackInfo, linkConfirmed: Bool = false) async {
        guard !Task.isCancelled else { return }
        let media = pb.media
        if let directURL = media.url?.trimmingCharacters(in: .whitespacesAndNewlines), !directURL.isEmpty {
            let checked = checkPartyLink(input: directURL)
            guard checked.ok else {
                resolveErrorKind = .generic
                resolveError = checked.urlOrReason
                partySwitchTask = nil
                return
            }
            let trustKey = "\(media.videoId)|\(checked.urlOrReason)"
            if !linkConfirmed, pb.by != model.watchParty.state?.me, !confirmedPartyLinkKeys.contains(trustKey) {
                let senderName = model.watchParty.state?.members.first(where: { $0.id == pb.by })?.name
                pendingPartyLinkConfirm = PendingPartyLinkConfirm(
                    playback: pb,
                    validatedURL: checked.urlOrReason,
                    senderName: senderName
                )
                partySwitchTask = nil
                return
            }
        }

        cancelTransientGestures()
        resolveTask?.cancel()
        resolveTask = nil
        controller.cancelUpNext()
        if !currentRequest.source.url.isEmpty {
            controller.saveProgressNow()
            scrobble(action: .stop)
            controller.setPaused(true)
        }

        if let directURL = media.url?.trimmingCharacters(in: .whitespacesAndNewlines), !directURL.isEmpty {
            let checked = checkPartyLink(input: directURL)
            guard checked.ok else {
                resolveErrorKind = .generic
                resolveError = checked.urlOrReason
                partySwitchTask = nil
                return
            }
            let name = media.label ?? media.videoId
            let viewing = ViewingLimit.active(for: model)
            if viewing.isRestricted {
                isResolvingSources = true
                resolveStatus = PolarL10n.string("apple_player.checkingViewingLimit", defaultValue: "Checking viewing limit…")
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
                    resolveErrorKind = .viewingLimit
                    resolveError = ViewingLimit.notice
                    partySwitchTask = nil
                    return
                }
            }
            guard !Task.isCancelled else { return }
            let isAnime = Self.isAnimeMedia(kind: media.kind, id: media.metaId)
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
                label: PolarL10n.string("apple_player.sharedLink", defaultValue: "Shared Link"),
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
                resumeAt: pb.expectedPosition,
                isAnime: isAnime
            )
            pendingResolveRequest = nil
            resolveError = nil
            resolveErrorKind = .generic
            isResolvingSources = false
            partySwitchTask = nil
            applyPlayerPreferences(isAnime: isAnime)
            currentRequest = nextReq
            resetScrobbleTracking()
            controller.start(request: nextReq, client: model.client, fresh: true)
            attachWatchPartyIfNeeded(videoId: nextReq.videoId, notifyChanged: false)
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
        var genres: [String] = []
        if let client = model.client,
           let detail = try? await client.meta(kind: media.kind, id: media.metaId) {
            card = detail.card
            episodes = detail.episodes
            genres = detail.genres
            if let matchedEp = episodes.first(where: { $0.id == media.videoId }) {
                episodeTitle = matchedEp.title
                season = season ?? matchedEp.season
                episode = episode ?? matchedEp.episode
            }
        }
        guard !Task.isCancelled else { return }

        let isAnime = Self.isAnimeMedia(kind: card.kind, id: card.id, genres: genres)
            || Self.isAnimeMedia(kind: media.kind, id: media.metaId)
        applyPlayerPreferences(isAnime: isAnime)

        let targetReq = SourceSheetRequest(
            card: card,
            videoId: media.videoId,
            subtitle: media.label,
            season: season,
            episode: episode,
            episodeTitle: episodeTitle,
            resumeAt: pb.expectedPosition,
            episodes: episodes,
            isAnime: isAnime,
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
        if !currentRequest.source.url.isEmpty {
            controller.setPaused(true)
        }
        applyPlayerPreferences(isAnime: req.isAnime)
        pendingResolveRequest = req
        resolveError = nil
        resolveErrorKind = .generic
        isResolvingSources = true
        resolveStatus = PolarL10n.string("apple_player.findingSource", defaultValue: "Finding source…")
        showControls = true
        hideTask?.cancel()

        let viewing = ViewingLimit.active(for: model)
        let fillerIDs = req.fillerEpisodeIDs.isEmpty ? currentRequest.fillerEpisodeIDs : req.fillerEpisodeIDs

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
                runtimeSec: req.runtimeSec,
                fillerEpisodeIDs: fillerIDs
            )
            pendingResolveRequest = nil
            currentRequest = playback
            isResolvingSources = false
            resetScrobbleTracking()
            controller.start(request: playback, client: model.client, fresh: fresh)
            attachWatchPartyIfNeeded(
                videoId: playback.videoId,
                notifyChanged: notifyPartyMediaChange && (!fresh || playback.videoId != initialRequest.videoId)
            )
            return
        }

        guard let client = model.client else {
            isResolvingSources = false
            resolveErrorKind = .generic
            resolveError = PolarL10n.string("apple_player.coreUnavailable", defaultValue: "Core is unavailable.")
            return
        }

        let episodesList = req.episodes.isEmpty ? currentRequest.episodes : req.episodes
        let hideAnime4k = req.isAnime && model.settings.animeNo4k
        let reqMetaId = req.card.id
        let reqVideoId = req.videoId

        resolveTask = Task { @MainActor in
            let savedURL: String? = await Task.detached(priority: .userInitiated) {
                SourceAutoPickPlanner.extractSavedURL(
                    from: client.progressFor(metaId: reqMetaId),
                    videoId: reqVideoId
                )
            }.value
            guard !Task.isCancelled else { return }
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
                    resolveErrorKind = .viewingLimit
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
                        runtimeSec: req.runtimeSec,
                        fillerEpisodeIDs: fillerIDs
                    )
                    pendingResolveRequest = nil
                    currentRequest = playback
                    isResolvingSources = false
                    resetScrobbleTracking()
                    controller.start(request: playback, client: client, fresh: fresh)
                    attachWatchPartyIfNeeded(
                        videoId: playback.videoId,
                        notifyChanged: notifyPartyMediaChange && (!fresh || playback.videoId != initialRequest.videoId)
                    )
                    return
                }
            }

            let result = await client.sourcesForOptions(
                kind: req.card.kind,
                videoId: req.videoId,
                device: model.currentDeviceCapabilities(),
                runtimeSec: req.runtimeSec,
                connectionMbps: nil,
                isAnime: req.isAnime,
                animeNo4k: false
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
                    resolveErrorKind = .noAddons
                    resolveError = PolarL10n.string(
                        "apple_player.noStreamingAddonsMessage",
                        defaultValue: "No streaming add-ons are enabled."
                    )
                } else if result.hidden > 0 {
                    resolveErrorKind = .allFiltered
                    resolveError = PolarL10n.format(
                        "apple_player.allSourcesHidden",
                        defaultValue: "All %1$lld sources are hidden by your filter settings.",
                        Int64(result.hidden)
                    )
                } else {
                    resolveErrorKind = .generic
                    resolveError = PolarL10n.string(
                        "apple_player.noPlayableSourcesForTitle",
                        defaultValue: "No playable sources found for this title."
                    )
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
                runtimeSec: req.runtimeSec,
                fillerEpisodeIDs: fillerIDs
            )
            let switchingEpisode = currentRequest.videoId != next.videoId
            pendingResolveRequest = nil
            currentRequest = next
            isResolvingSources = false
            resetScrobbleTracking()
            controller.start(request: next, client: client, fresh: fresh)
            attachWatchPartyIfNeeded(videoId: next.videoId, notifyChanged: notifyPartyMediaChange && switchingEpisode)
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
    private func autoAdvance(to ep: Episode, fromCredits: Bool = false) {
        let limit = model.settings.stillWatchingAfter
        if limit > 0 && autoAdvancedInRow >= limit {
            controller.setPaused(true)
            pendingAdvance = ep
            pendingAdvanceFromCredits = fromCredits
            if reduceMotion {
                askingStillWatching = true
            } else {
                withAnimation(.easeOut(duration: 0.2)) { askingStillWatching = true }
            }
            return
        }
        autoAdvancedInRow += 1
        if fromCredits || controller.ended {
            if let completed = controller.makeCompletedResume() {
                model.markWatched(resume: completed)
                completedVideoId = currentRequest.videoId
            } else {
                controller.saveProgressNow(flush: true)
            }
            scrobble(action: .stop, forceComplete: true)
        } else {
            controller.saveProgressNow(flush: true)
            scrobble(action: .stop)
        }
        guard model.settings.autoPickSource else {
            openEpisodeSources(ep, saveCurrentProgress: false)
            return
        }
        let activeStreamJson = (controller.activeSource ?? currentRequest.source).streamJson
        let bingeGroup = SourceAutoPickPlanner.extractBingeGroup(from: activeStreamJson)
        let expectedRuntime = controller.duration > 0 ? controller.duration : currentRequest.runtimeSec

        let savedResume = model.progressForVideo(metaId: currentRequest.card.id, videoId: ep.id)
        let nextReq = SourceSheetRequest(
            card: currentRequest.card,
            videoId: ep.id,
            subtitle: "\(L10n.Media.seasonEpisode(season: Int(ep.season), episode: Int(ep.episode))) · \(ep.title)",
            season: ep.season,
            episode: ep.episode,
            episodeTitle: ep.title,
            resumeAt: savedResume,
            runtimeSec: expectedRuntime,
            episodes: currentRequest.episodes,
            isAnime: currentRequest.isAnime,
            autoStart: true,
            fillerEpisodeIDs: currentRequest.fillerEpisodeIDs
        )
        resolveAndStart(nextReq, preferredBingeGroup: bingeGroup, fresh: true)
    }

    private var stillWatchingPrompt: some View {
        ZStack {
            Rectangle().fill(.ultraThinMaterial).overlay(Color.black.opacity(0.82)).ignoresSafeArea()
            VStack(spacing: 18) {
                Text(L10n.Player.stillWatching)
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
                let fromCredits = pendingAdvanceFromCredits
                pendingAdvance = nil
                pendingAdvanceFromCredits = false
                autoAdvance(to: ep, fromCredits: fromCredits)
            } else {
                controller.setPaused(false)
            }
        } label: {
            Text(L10n.Browse.continueWatching)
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
            Text(PolarL10n.string("apple_player.exit", defaultValue: "Exit"))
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

    var body: some View {
        // Keying by `id` mounts a fresh burst per double-tap so rapid consecutive taps
        // never coalesce `animate = false -> true` within the same SwiftUI transaction.
        DoubleTapRippleBurst(side: side)
            .id(id)
    }
}

private struct DoubleTapRippleBurst: View {
    let side: SkipTransportButton.Direction

    @Environment(\.motionReduced) private var reduceMotion
    @State private var animate = false

    var body: some View {
        GeometryReader { geo in
            Circle()
                .fill(
                    RadialGradient(
                        colors: [Color.white.opacity(0.28), Color.white.opacity(0.08), .clear],
                        center: .center,
                        startRadius: 8,
                        endRadius: geo.size.height * 0.52
                    )
                )
                .frame(width: geo.size.height * 1.05, height: geo.size.height * 1.05)
                .scaleEffect(animate ? 1.18 : 0.42)
                .opacity(animate ? 0 : 1)
                .position(
                    x: side == .back ? geo.size.width * 0.16 : geo.size.width * 0.84,
                    y: geo.size.height * 0.5
                )
        }
        .environment(\.layoutDirection, .leftToRight)
        .ignoresSafeArea()
        .onAppear {
            if reduceMotion {
                animate = true
            } else {
                withAnimation(.easeOut(duration: 0.38)) {
                    animate = true
                }
            }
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

/// Polarity bare 68pt skip button (`#20 Sec 5`): crisp custom open-arc vector that rotates ±38° and
/// slides the accumulated jump (`−10`, `+20`, `+30`) outward on tap or double-tap, folding back after 900ms.
private struct SkipTransportButton: View {
    enum Direction { case back, forward }

    let direction: Direction
    let seconds: Int
    let kick: Int
    let onlyWhenActive: Bool
    var compact: Bool = false
    var kickOffset: CGFloat = 50
    let onTap: () -> Void

    @Environment(\.motionReduced) private var reduceMotion
    @State private var isOut = false
    @State private var totalSeconds = 10
    @State private var arrowAngle: Double = 0
    @State private var totalScale: CGFloat = 1.0
    @State private var kickGeneration: UInt64 = 0
    @State private var settleTask: Task<Void, Never>?
    @State private var foldTask: Task<Void, Never>?

    var body: some View {
        let visible = !onlyWhenActive || isOut
        let arcSize: CGFloat = compact ? 42 : 48
        Button(action: onTap) {
            ZStack {
                SkipArcShape()
                    .stroke(
                        Color.white.opacity(0.95),
                        style: StrokeStyle(
                            lineWidth: compact ? 2.15 : 2.4,
                            lineCap: .round,
                            lineJoin: .round
                        )
                    )
                    .frame(width: arcSize, height: arcSize)
                    .scaleEffect(x: direction == .back ? -1 : 1, y: 1)
                    .rotationEffect(.degrees(reduceMotion ? 0 : arrowAngle))

                Text("\(seconds)")
                    .font(.polar(compact ? 13 : 14.5, weight: .semibold).monospacedDigit())
                    .foregroundStyle(.white.opacity(0.95))
                    .offset(y: 0.5)
                    .opacity(isOut ? 0 : 1)
                    .scaleEffect(isOut ? 0.65 : 1.0)

                Text("\(direction == .back ? "−" : "+")\(totalSeconds)")
                    .font(.polar(18, weight: .semibold).monospacedDigit())
                    .foregroundStyle(.white)
                    .scaleEffect(reduceMotion ? 1.0 : totalScale)
                    .offset(x: isOut ? (direction == .back ? -kickOffset : kickOffset) : 0)
                    .opacity(isOut ? 1 : 0)
            }
            .shadow(color: .black.opacity(0.42), radius: 4, y: 1)
            .frame(width: 68, height: 68)
            .contentShape(Circle())
            .opacity(visible ? 1 : 0)
        }
        .buttonStyle(PolarIconPressStyle())
        // Keep skip arc direction, −10/+10 sign placement, and horizontal kick physically accurate under RTL.
        .environment(\.layoutDirection, .leftToRight)
        .accessibilityLabel(
            direction == .back
                ? PolarL10n.format("apple_player.a11ySkipBackSeconds", defaultValue: "Skip back %1$lld seconds", Int64(seconds))
                : PolarL10n.format("apple_player.a11ySkipForwardSeconds", defaultValue: "Skip forward %1$lld seconds", Int64(seconds))
        )
        .onChange(of: kick) { oldVal, newVal in
            guard newVal > oldVal else { return }
            let delta = max(1, newVal - oldVal) * seconds
            totalSeconds = isOut ? (totalSeconds + delta) : delta
            kickGeneration &+= 1
            let gen = kickGeneration
            settleTask?.cancel()
            settleTask = nil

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
                settleTask = Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(110))
                    guard !Task.isCancelled, kickGeneration == gen else { return }
                    withAnimation(.easeOut(duration: 0.20)) {
                        arrowAngle = 0
                        totalScale = 1.0
                    }
                }
            }

            foldTask?.cancel()
            foldTask = Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(900))
                guard !Task.isCancelled, kickGeneration == gen else { return }
                if reduceMotion {
                    isOut = false
                } else {
                    withAnimation(.easeOut(duration: 0.22)) {
                        isOut = false
                    }
                }
            }
        }
        .onDisappear {
            settleTask?.cancel()
            settleTask = nil
            foldTask?.cancel()
            foldTask = nil
        }
    }
}

// MARK: - Horizontal Netflix/Polarity Episode Rail Overlay (`src/components/player/EpisodeRail.tsx`)

private struct PlayerEpisodeRailOverlay: View {
    let card: Card
    let episodes: [Episode]
    let currentVideoId: String
    /// Isolated playback clock read only by the active episode card's 3pt progress bar.
    let clock: PlayerClockState
    let isAnime: Bool
    let fillerEpisodeIDs: Set<String>
    @Bindable var model: AppModel
    let onSelect: (Episode) -> Void
    var onDownloadStatus: ((String) -> Void)? = nil
    let onClose: () -> Void

    @State private var selectedSeason: UInt32
    @State private var progress: [String: Resume] = [:]
    @State private var resolvingDownloadIds: Set<String> = []
    @State private var downloadResolveTasks: [String: Task<Void, Never>] = [:]
    @Environment(\.polarSpoilers) private var spoilers
    @Environment(\.polarAccent) private var accentColor

    init(
        card: Card,
        episodes: [Episode],
        currentVideoId: String,
        clock: PlayerClockState,
        isAnime: Bool,
        fillerEpisodeIDs: Set<String> = [],
        model: AppModel,
        onSelect: @escaping (Episode) -> Void,
        onDownloadStatus: ((String) -> Void)? = nil,
        onClose: @escaping () -> Void
    ) {
        self.card = card
        self.episodes = episodes
        self.currentVideoId = currentVideoId
        self.clock = clock
        self.isAnime = isAnime
        self.fillerEpisodeIDs = fillerEpisodeIDs
        self.model = model
        self.onSelect = onSelect
        self.onDownloadStatus = onDownloadStatus
        self.onClose = onClose
        let initialSeason = episodes.first(where: { $0.id == currentVideoId })?.season
            ?? episodes.first?.season
            ?? 1
        self._selectedSeason = State(initialValue: initialSeason)
    }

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
                                    let name = season == 0 ? L10n.Media.specials : L10n.Media.seasonNumber(season: Int(season))
                                    if season == selectedSeason {
                                        Label(name, systemImage: "checkmark")
                                    } else {
                                        Text(name)
                                    }
                                }
                            }
                        } label: {
                            HStack(spacing: 8) {
                                Text(selectedSeason == 0 ? L10n.Media.specials : L10n.Media.seasonNumber(season: Int(selectedSeason)))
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
                        Text(selectedSeason == 0 ? L10n.Media.specials : L10n.Media.seasonNumber(season: Int(selectedSeason)))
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
                    .buttonStyle(PolarIconPressStyle())
                    .accessibilityLabel(PolarL10n.string("apple_player.a11yCloseEpisodes", defaultValue: "Close Episodes"))
                }
                .padding(.horizontal, 20)
                .padding(.top, 12)

                // Vertically scrollable container around the horizontal rail so overviews never clip in compact landscape.
                ScrollView(.vertical, showsIndicators: false) {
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
                        .polarImmediateScrollTouches()
                        .task(id: card.id) {
                            guard let client = model.client else { return }
                            let metaId = card.id
                            let entries = await Task.detached(priority: .userInitiated) {
                                client.progressFor(metaId: metaId)
                            }.value
                            guard !Task.isCancelled else { return }
                            progress = Dictionary(entries.map { ($0.videoId, $0) }, uniquingKeysWith: { a, _ in a })
                        }
                        .task(id: selectedSeason) {
                            guard seasonEpisodes.contains(where: { $0.id == currentVideoId }) else { return }
                            await Task.yield()
                            proxy.scrollTo(currentVideoId, anchor: .leading)
                        }
                    }
                }
                .polarImmediateScrollTouches()
            }
        }
        .environment(\.colorScheme, .dark)
        .preferredColorScheme(.dark)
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
        let hideStill = spoilers.blurStills && !state.watched && !isPlaying
        let meta = episodeMeta(ep, state: state, progress: saved, runtime: nil)
        return VStack(alignment: .leading, spacing: 8) {
            Button {
                if !isPlaying {
                    onSelect(ep)
                }
            } label: {
                ZStack {
                    if hideStill {
                        PolarImage(url: ep.thumbnail ?? card.background, maxPixelSize: 520)
                            .frame(width: 248, height: 140)
                            .blur(radius: 22)
                            .brightness(-0.3)
                            .scaleEffect(1.15)
                            .frame(width: 248, height: 140)
                            .clipped()
                    } else {
                        PolarImage(url: ep.thumbnail ?? card.background, maxPixelSize: 520)
                            .frame(width: 248, height: 140)
                            .clipped()
                    }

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
                        Text(PolarL10n.string("apple_player.playingBadge", defaultValue: "Playing"))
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
                            .accessibilityLabel(PolarL10n.string("apple_player.watched", defaultValue: "Watched"))
                    }
                }
                .overlay(alignment: .topTrailing) {
                    if isAnime && fillerEpisodeIDs.contains(ep.id) {
                        Text(PolarL10n.string("apple_detail.fillerBadge", defaultValue: "Filler"))
                            .font(.polar(10.5, weight: .bold))
                            .foregroundStyle(PolarColors.warning)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(Color.black.opacity(0.76), in: Capsule())
                            .overlay(Capsule().strokeBorder(PolarColors.warning.opacity(0.45), lineWidth: 0.75))
                            .padding(8)
                    }
                }
                .overlay(alignment: .bottom) {
                    EpisodeRailProgressBar(
                        clock: clock,
                        isPlaying: isPlaying,
                        savedFraction: state.fraction,
                        watched: state.watched,
                        width: 248,
                        accentColor: accentColor
                    )
                }
                .frame(width: 248, height: 140)
                .background(Color.white.opacity(0.06))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .buttonStyle(PosterPressStyle())
            .disabled(state.unreleased && !isPlaying)
            .accessibilityLabel(
                isPlaying
                    ? PolarL10n.format(
                        "apple_player.a11yEpisodePlaying",
                        defaultValue: "%1$lld. %2$@, playing",
                        Int64(ep.episode),
                        ep.title.isEmpty ? L10n.Media.episodeNumber(episode: Int(ep.episode)) : ep.title
                    )
                    : "\(ep.episode). \(ep.title.isEmpty ? L10n.Media.episodeNumber(episode: Int(ep.episode)) : ep.title)"
            )

            HStack(alignment: .center, spacing: 8) {
                Text("\(ep.episode). \(ep.title.isEmpty ? L10n.Media.episodeNumber(episode: Int(ep.episode)) : ep.title)")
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
                    .accessibilityLabel(
                        offline?.state == .done
                            ? PolarL10n.string("apple_player.downloaded", defaultValue: "Downloaded")
                            : PolarL10n.format("apple_player.a11yDownloadEpisode", defaultValue: "Download episode %1$lld", Int64(ep.episode))
                    )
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
            let result = await client.sourcesForOptions(
                kind: card.kind,
                videoId: ep.id,
                device: model.currentDeviceCapabilities(),
                runtimeSec: nil,
                connectionMbps: nil,
                isAnime: isAnime,
                animeNo4k: false
            )
            guard !Task.isCancelled else { return }
            let candidates = SourceAutoPickPlanner.buildCandidates(
                from: result.sources,
                settings: model.settings,
                isAnime: isAnime,
                hideAnime4k: isAnime && model.settings.animeNo4k,
                tracker: SourceReliabilityTracker.shared
            )
            let downloadable = candidates.first { src in
                let lower = src.url.lowercased()
                return lower.hasPrefix("http://") || lower.hasPrefix("https://")
            }
            if let best = downloadable {
                let req = SourceSheetRequest(
                    card: card,
                    videoId: ep.id,
                    subtitle: "\(L10n.Media.seasonEpisode(season: Int(ep.season), episode: Int(ep.episode))) · \(ep.title)",
                    season: ep.season,
                    episode: ep.episode,
                    episodeTitle: ep.title,
                    resumeAt: 0,
                    episodes: episodes,
                    isAnime: isAnime,
                    fillerEpisodeIDs: fillerEpisodeIDs
                )
                let epCode = L10n.Media.seasonEpisode(season: Int(ep.season), episode: Int(ep.episode))
                do {
                    _ = try model.startDownload(source: best, request: req)
                    onDownloadStatus?(
                        PolarL10n.format("apple_player.downloadStartedForEpisode", defaultValue: "Download started for %1$@", epCode)
                    )
                } catch {
                    let safeError = SourceRedactor.maskText(CoreDiagnostics.redact(error.localizedDescription))
                    onDownloadStatus?(safeError)
                }
            } else {
                let epCode = L10n.Media.seasonEpisode(season: Int(ep.season), episode: Int(ep.episode))
                onDownloadStatus?(
                    PolarL10n.format("apple_player.noDownloadableSourceForEpisode", defaultValue: "No downloadable source found for %1$@", epCode)
                )
            }
        }
    }
}

/// Leaf progress bar isolating `PlayerClockState` reads to the active episode card inside `PlayerEpisodeRailOverlay`.
private struct EpisodeRailProgressBar: View {
    let clock: PlayerClockState
    let isPlaying: Bool
    let savedFraction: Double
    let watched: Bool
    let width: CGFloat
    let accentColor: Color

    var body: some View {
        let fraction: Double = {
            if isPlaying {
                let dur = clock.duration
                guard dur > 0 else { return 0 }
                return min(max(clock.position / dur, 0), 1)
            }
            return savedFraction
        }()
        if fraction > 0 && (isPlaying || !watched) {
            ZStack(alignment: .leading) {
                Rectangle().fill(Color.white.opacity(0.3))
                Rectangle()
                    .fill(accentColor)
                    .frame(width: width * max(fraction, 0.03))
            }
            .environment(\.layoutDirection, .leftToRight)
            .frame(width: width, height: 3)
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
