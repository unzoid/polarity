import Foundation
import Observation
import PolarFFI

private final class WatchPartyTeardownBox: @unchecked Sendable {
    private let lock = NSLock()
    private var socket: URLSessionWebSocketTask?
    private var tasks: [Task<Void, Never>] = []

    func setSocket(_ task: URLSessionWebSocketTask?) {
        lock.lock()
        socket = task
        lock.unlock()
    }

    func setTasks(_ active: [Task<Void, Never>?]) {
        lock.lock()
        tasks = active.compactMap { $0 }
        lock.unlock()
    }

    func cancelAll() {
        lock.lock()
        let currentSocket = socket
        let currentTasks = tasks
        socket = nil
        tasks = []
        lock.unlock()
        for task in currentTasks {
            task.cancel()
        }
        currentSocket?.cancel(with: .normalClosure, reason: nil)
    }
}

/// Native iOS/iPadOS Watch Party transport & state controller bridging Rust [`PolarClient`]
/// (`polar-party`) to Apple's built-in `URLSessionWebSocketTask` (zero third-party WebSocket deps).
@Observable
@MainActor
public final class WatchPartySession {
    public private(set) var state: PartySnapshot?
    public private(set) var exitNotice: PartyExitInfo?
    public var errorMessage: String?

    /// Active room playback media tracked independently of ticking `expectedPosition`
    /// so screens can observe host episode/movie switches without 2Hz redraw churn.
    public private(set) var roomPlaybackMedia: PartyMediaInfo?
    public private(set) var roomPlaybackBy: String?
    public private(set) var roomMediaChangeToken: UInt64 = 0
    public private(set) var latestMediaChangePlayback: PartyPlaybackInfo?
    public private(set) var stateRefreshedAt: Date = .distantPast

    private weak var client: PolarClient?
    private let teardown = WatchPartyTeardownBox()
    private var socket: URLSessionWebSocketTask? {
        didSet { teardown.setSocket(socket) }
    }
    private var socketGeneration: UInt64 = 0
    private var receiveTask: Task<Void, Never>? {
        didSet { syncTeardownTasks() }
    }
    private var tickTask: Task<Void, Never>? {
        didSet { syncTeardownTasks() }
    }
    private var reconnectTask: Task<Void, Never>? {
        didSet { syncTeardownTasks() }
    }
    private var followerTask: Task<Void, Never>? {
        didSet { syncTeardownTasks() }
    }
    private weak var attachedController: PolarPlayerController?
    private var attachedVideoId: String?
    private var lastReportedPaused: Bool?
    private var lastObservedPosition: Double = 0
    private var lastPositionReportAt: Date = .distantPast
    private var lastRemotePauseAt: Date = .distantPast
    private var lastRemoteSeekAt: Date = .distantPast
    private var lastPlayOrSeekAt: Date = .distantPast
    private var bufferingBeganAt: Date?
    private var reportedBuffering: Bool = false
    private var reportedAway: Bool?
    private var reportedWaiting: Bool?
    private var lastResyncCount: UInt64 = 0
    private var reconnecting = false
    private var reconnectAttempts = 0

    public init(client: PolarClient? = nil) {
        self.client = client
    }

    deinit {
        teardown.cancelAll()
    }

    private func syncTeardownTasks() {
        teardown.setTasks([receiveTask, tickTask, reconnectTask, followerTask])
    }

    public func bind(client: PolarClient?) {
        self.client = client
        refreshState()
    }

    public func refreshState() {
        guard let client else {
            if state != nil { state = nil }
            if exitNotice != nil { exitNotice = nil }
            updateRoomMediaTracking(from: nil)
            return
        }
        let nextState = client.partyState()
        let nextExit = client.partyExit()
        if nextState != state {
            state = nextState
        }
        if nextState != nil {
            stateRefreshedAt = Date()
        }
        if nextExit != exitNotice {
            exitNotice = nextExit
        }
        updateRoomMediaTracking(from: nextState)
    }

    private func updateRoomMediaTracking(from snapshot: PartySnapshot?) {
        guard let snapshot, !snapshot.knocking, let playback = snapshot.playback else {
            if roomPlaybackMedia != nil { roomPlaybackMedia = nil }
            if roomPlaybackBy != nil { roomPlaybackBy = nil }
            if latestMediaChangePlayback != nil { latestMediaChangePlayback = nil }
            return
        }
        let media = playback.media
        if roomPlaybackMedia?.videoId != media.videoId || roomPlaybackMedia?.url != media.url {
            roomPlaybackMedia = media
            roomPlaybackBy = playback.by
            latestMediaChangePlayback = playback
            roomMediaChangeToken &+= 1
        } else if roomPlaybackBy != playback.by {
            roomPlaybackBy = playback.by
        }
    }

    public var isInParty: Bool { state != nil }

    /// `true` while a live `PolarPlayerController` is attached to this Watch Party session.
    public var isPlayerAttached: Bool {
        attachedController != nil && attachedVideoId != nil
    }

    /// `true` only when a live `PolarPlayerController` is actively playing `videoId`.
    public func isPlayerAttached(to videoId: String) -> Bool {
        attachedController != nil && attachedVideoId == videoId
    }

    /// Computes smoothly advancing room playback position for UI labels (`TimelineView`)
    /// without forcing 2Hz `@Observable` invalidations on `state`.
    public func estimatedRoomPosition(at now: Date = Date()) -> Double? {
        guard let pb = state?.playback else { return nil }
        if pb.paused || pb.held {
            return pb.expectedPosition
        }
        let elapsed = max(0, now.timeIntervalSince(stateRefreshedAt))
        return pb.expectedPosition + elapsed
    }

    /// Lifecycle hook for `.background`: marks member away when not playing background audio
    /// so a suspended device never holds the room on buffering/loading gates.
    public func handleBackground(isPlayingAudio: Bool = false) {
        guard let client, state != nil, !isPlayingAudio else { return }
        if reportedAway != true {
            reportedAway = true
            applyOutbound(client.partySetAway(away: true))
        }
    }

    /// Lifecycle hook for `.active`: clears away state if watching the room video and
    /// proactively reconnects any WebSocket suspended by iOS in the background.
    public func handleForeground() {
        guard let client, state != nil else { return }
        if let videoId = attachedVideoId, isOnRoomVideo(videoId) {
            if reportedAway != false {
                reportedAway = false
                applyOutbound(client.partySetAway(away: false))
            }
        }
        let socketAlive = socket?.state == .running
        if !socketAlive || state?.status != .live {
            Task { @MainActor [weak self] in
                await self?.connectSocket()
            }
        }
    }

    private func isOnRoomVideo(_ videoId: String) -> Bool {
        guard let roomVideo = state?.playback?.media.videoId else { return true }
        return roomVideo == videoId
    }

    public func inviteShareURL(code: String) -> URL {
        let normalized = normalizePartyCode(input: code)
        var components = URLComponents()
        components.scheme = "https"
        components.host = "getpolar.app"
        components.path = "/party/"
        components.queryItems = [URLQueryItem(name: "t", value: normalized)]
        return components.url ?? URL(fileURLWithPath: "/")
    }

    public func deepLinkURL(code: String) -> URL {
        let normalized = normalizePartyCode(input: code)
        var components = URLComponents()
        components.scheme = "polarity"
        components.host = "party"
        components.path = "/\(normalized)"
        return components.url ?? URL(fileURLWithPath: "/")
    }

    /// Maps canonical Rust `polar-party` member status strings to localized user-facing labels.
    public nonisolated static func localizedMemberStatus(_ raw: String) -> String {
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "disconnected":
            return PolarL10n.string("apple_player.memberStatusDisconnected", defaultValue: "Disconnected")
        case "reconnecting":
            return PolarL10n.string("apple_player.memberStatusReconnecting", defaultValue: "Reconnecting")
        case "away":
            return PolarL10n.string("apple_player.memberStatusAway", defaultValue: "Away")
        case "loading":
            return PolarL10n.string("apple_player.memberStatusLoading", defaultValue: "Loading")
        case "buffering":
            return PolarL10n.string("apple_player.memberStatusBuffering", defaultValue: "Buffering")
        case "paused":
            return PolarL10n.string("apple_player.memberStatusPaused", defaultValue: "Paused")
        case "watching":
            return PolarL10n.string("apple_player.memberStatusWatching", defaultValue: "Watching")
        default:
            return raw
        }
    }

    // MARK: - Room Lifecycle

    @discardableResult
    public func startParty(media: PartyMediaInfo, position: Double, paused: Bool) async -> String? {
        guard let client else {
            errorMessage = PolarL10n.string("apple_player.coreUnavailable", defaultValue: "Core is unavailable.")
            return nil
        }
        errorMessage = nil
        reconnectAttempts = 0
        let started = client.partyStart(media: media, position: position, paused: paused)
        applyOutbound(started.outbound)
        refreshState()
        await connectSocket()
        return state != nil ? started.code : nil
    }

    public func joinParty(code: String) async {
        guard let client else {
            errorMessage = PolarL10n.string("apple_player.coreUnavailable", defaultValue: "Core is unavailable.")
            return
        }
        errorMessage = nil
        reconnectAttempts = 0
        do {
            let joined = try client.partyJoin(code: code)
            applyOutbound(joined.outbound)
            refreshState()
            await connectSocket()
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    public func leaveParty() {
        guard let client else { return }
        detachPlayer()
        let out = client.partyLeave()
        detachAndCloseSocket(flushing: out.frames)
        refreshState()
    }

    public func endParty() {
        guard let client else { return }
        detachPlayer()
        let out = client.partyEnd()
        detachAndCloseSocket(flushing: out.frames)
        refreshState()
    }

    public func dismissExit() {
        client?.partyDismissExit()
        refreshState()
    }

    // MARK: - Room Controls, Chat & Reactions

    public func sendReaction(_ emoji: String) {
        guard let client else { return }
        applyOutbound(client.partySendReaction(emoji: emoji))
        refreshState()
    }

    public func sendChat(_ text: String) {
        guard let client else { return }
        applyOutbound(client.partySendChat(text: text))
        refreshState()
    }

    /// Broadcasts a media switch (e.g. advancing to the next episode) to everyone in the room.
    public func notifyMediaChanged(media: PartyMediaInfo, position: Double = 0, paused: Bool = false) {
        guard let client, state != nil else { return }
        applyOutbound(client.partyAct(media: media, paused: paused, position: position))
        refreshState()
    }

    public func syncNow() {
        guard let client else { return }
        client.partySyncNow()
        if let controller = attachedController {
            let actions = client.partyFollowerJump(engine: snapshot(for: controller))
            applyFollowerActions(actions, to: controller)
        }
        refreshState()
    }

    public func syncEveryone(position: Double? = nil) {
        guard let client else { return }
        applyOutbound(client.partySyncEveryone(position: position))
        refreshState()
    }

    public func setQuiet(_ on: Bool) {
        client?.partySetQuiet(on: on)
        refreshState()
    }

    public func updateRules(
        locked: Bool? = nil,
        hostOnlyControl: Bool? = nil,
        waitForLoading: Bool? = nil,
        waitForStalls: Bool? = nil,
        approveJoins: Bool? = nil
    ) {
        guard let client else { return }
        let out = client.partySetRules(
            locked: locked,
            hostOnlyControl: hostOnlyControl,
            waitForLoading: waitForLoading,
            waitForStalls: waitForStalls,
            approveJoins: approveJoins
        )
        applyOutbound(out)
        refreshState()
    }

    public func admit(memberId: String) {
        guard let client else { return }
        applyOutbound(client.partyAdmit(memberId: memberId))
        refreshState()
    }

    public func deny(memberId: String) {
        guard let client else { return }
        applyOutbound(client.partyDeny(memberId: memberId))
        refreshState()
    }

    public func makeHost(memberId: String) {
        guard let client else { return }
        applyOutbound(client.partyMakeHost(memberId: memberId))
        refreshState()
    }

    public func kick(memberId: String) {
        guard let client else { return }
        applyOutbound(client.partyKick(memberId: memberId))
        refreshState()
    }

    public func partyLog() -> String {
        #if os(tvOS)
        let platform = "Platform: tvOS/SwiftUI"
        #else
        let platform = "Platform: iOS/SwiftUI"
        #endif
        guard let raw = client?.partyLog(about: [platform]) else {
            return "Not in a watch party."
        }
        return CoreDiagnostics.redact(raw)
    }

    // MARK: - Player Follower Attachment

    public func attachPlayer(_ controller: PolarPlayerController, videoId: String) {
        guard let client else { return }
        detachPlayer()
        attachedController = controller
        attachedVideoId = videoId
        lastReportedPaused = controller.paused
        lastObservedPosition = controller.position
        lastPlayOrSeekAt = Date()
        bufferingBeganAt = nil
        reportedBuffering = false
        reportedAway = nil
        reportedWaiting = nil
        lastResyncCount = state?.resync ?? 0
        client.partyFollowerAttach(videoId: videoId)

        let onRoom = isOnRoomVideo(videoId)
        reportedAway = !onRoom
        applyOutbound(client.partySetAway(away: !onRoom))
        if onRoom {
            let waiting = controller.duration <= 0 && controller.position <= 0.05
            reportedWaiting = waiting
            applyOutbound(client.partySetWaiting(waiting: waiting))
        }

        followerTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(250))
                guard !Task.isCancelled, let self else { break }
                self.stepFollower()
            }
        }
    }

    public func detachPlayer() {
        followerTask?.cancel()
        followerTask = nil
        if let client, let controller = attachedController {
            let actions = client.partyFollowerDetach()
            applyFollowerActions(actions, to: controller)
            controller.setTemporarySpeed(nil)
            if reportedBuffering {
                reportedBuffering = false
                applyOutbound(client.partySetBuffering(buffering: false))
            }
            if reportedAway != true {
                reportedAway = true
                applyOutbound(client.partySetAway(away: true))
            }
        }
        attachedController = nil
        attachedVideoId = nil
        lastReportedPaused = nil
        bufferingBeganAt = nil
        reportedBuffering = false
        reportedAway = nil
        reportedWaiting = nil
    }

    /// Optional immediate play/pause notification from player controls to avoid 250ms polling lag.
    public func notifyLocalPlayPause() {
        guard let client, let controller = attachedController, let videoId = attachedVideoId, state != nil else {
            return
        }
        guard isOnRoomVideo(videoId) else { return }
        let snap = snapshot(for: controller)
        lastReportedPaused = snap.paused
        if !snap.paused {
            lastPlayOrSeekAt = Date()
        }
        if Date().timeIntervalSince(lastRemotePauseAt) >= 0.75 {
            applyOutbound(client.partyFollowerOnPlayPause(engine: snap))
        }
    }

    /// Optional immediate seek notification from player controls to avoid 250ms polling lag.
    public func notifyLocalSeek(to position: Double) {
        guard let client, let controller = attachedController, let videoId = attachedVideoId, state != nil else {
            return
        }
        guard isOnRoomVideo(videoId) else { return }
        lastObservedPosition = position
        lastPlayOrSeekAt = Date()
        bufferingBeganAt = nil
        if Date().timeIntervalSince(lastRemoteSeekAt) >= 1.2 {
            var snap = snapshot(for: controller)
            snap.currentTime = position
            client.partyFollowerOnSeeking(engine: snap)
        }
    }

    private func stepFollower() {
        guard let client, let controller = attachedController, let videoId = attachedVideoId, state != nil else {
            return
        }
        let now = Date()
        let onRoom = isOnRoomVideo(videoId)
        if !onRoom {
            if reportedAway != true {
                reportedAway = true
                applyOutbound(client.partySetAway(away: true))
            }
            if reportedBuffering {
                reportedBuffering = false
                bufferingBeganAt = nil
                applyOutbound(client.partySetBuffering(buffering: false))
            }
            return
        }
        if reportedAway != false {
            reportedAway = false
            applyOutbound(client.partySetAway(away: false))
        }

        let snap = snapshot(for: controller)

        // Separate play/pause vs seek echo suppression (never triggered by routine `.setRate` nudges).
        let suppressPauseEcho = now.timeIntervalSince(lastRemotePauseAt) < 0.75
        let suppressSeekEcho = now.timeIntervalSince(lastRemoteSeekAt) < 1.2

        if let prevPaused = lastReportedPaused, prevPaused != snap.paused {
            lastReportedPaused = snap.paused
            if !snap.paused {
                lastPlayOrSeekAt = now
            }
            if !suppressPauseEcho {
                applyOutbound(client.partyFollowerOnPlayPause(engine: snap))
            }
        } else {
            lastReportedPaused = snap.paused
        }

        // Detect both paused seeks (>= 0.30s, matching Rust `PAUSED_MOVE = 0.25s`) and playing seeks (> 2.0s).
        let roomHeld = state?.playback.map { $0.paused || $0.held } ?? snap.paused
        let seekThreshold = roomHeld ? 0.30 : 2.0
        let expectedDelta = snap.paused ? 0.0 : (0.25 * max(snap.playbackRate, 0.25))
        let positionJump = abs((snap.currentTime - lastObservedPosition) - expectedDelta)
        if positionJump > seekThreshold {
            lastPlayOrSeekAt = now
            bufferingBeganAt = nil
            if !suppressSeekEcho {
                client.partyFollowerOnSeeking(engine: snap)
            }
        }
        lastObservedPosition = snap.currentTime

        if let currentResync = state?.resync, currentResync != lastResyncCount {
            lastResyncCount = currentResync
            let jumpActions = client.partyFollowerJump(engine: snap)
            applyFollowerActions(jumpActions, to: controller)
        }

        // Update initial loading wait only on transitions.
        let waiting = !snap.started
        if reportedWaiting != waiting {
            reportedWaiting = waiting
            applyOutbound(client.partySetWaiting(waiting: waiting))
        }

        // Debounce buffering stalls (3s right after play/seek, 1s normally — matches `follower.rs::stall_shown_after`).
        if snap.started && snap.buffering && !snap.paused {
            if bufferingBeganAt == nil {
                bufferingBeganAt = now
            }
            let graceDelay = now.timeIntervalSince(lastPlayOrSeekAt) < 2.0 ? 3.0 : 1.0
            if let began = bufferingBeganAt, now.timeIntervalSince(began) >= graceDelay, !reportedBuffering {
                reportedBuffering = true
                applyOutbound(client.partySetBuffering(buffering: true))
            }
        } else {
            bufferingBeganAt = nil
            if reportedBuffering {
                reportedBuffering = false
                applyOutbound(client.partySetBuffering(buffering: false))
            }
        }

        let step = client.partyFollowerTick(engine: snap)
        applyFollowerActions(step.actions, to: controller)
        applyOutbound(step.outbound)

        // Periodically report playback position for "X s behind" indicators once playback has started.
        if snap.started && now.timeIntervalSince(lastPositionReportAt) >= 4.0 {
            lastPositionReportAt = now
            applyOutbound(
                client.partyReportPosition(
                    videoId: videoId,
                    position: snap.currentTime,
                    paused: snap.paused || reportedBuffering,
                    stalled: reportedBuffering
                )
            )
        }
    }

    private func snapshot(for controller: PolarPlayerController) -> PartyEngineState {
        let started = controller.duration > 0 || controller.position > 0.05
        return PartyEngineState(
            currentTime: controller.position,
            duration: controller.duration,
            paused: controller.paused,
            ended: controller.duration > 0 && controller.position >= controller.duration - 0.5,
            playbackRate: controller.effectiveSpeed,
            started: started,
            buffering: controller.buffering
        )
    }

    private func applyFollowerActions(_ actions: [PartyFollowerAction], to controller: PolarPlayerController) {
        guard !actions.isEmpty else { return }
        let now = Date()
        for action in actions {
            switch action {
            case .play:
                lastRemotePauseAt = now
                lastPlayOrSeekAt = now
                if controller.paused {
                    controller.setPaused(false)
                }
                lastReportedPaused = false
            case .pause:
                lastRemotePauseAt = now
                if !controller.paused {
                    controller.setPaused(true)
                }
                lastReportedPaused = true
            case let .seek(position):
                lastRemoteSeekAt = now
                lastPlayOrSeekAt = now
                bufferingBeganAt = nil
                controller.seek(to: position)
                lastObservedPosition = position
            case let .setRate(rate):
                if abs(controller.effectiveSpeed - rate) > 0.005 {
                    controller.setTemporarySpeed(abs(rate - controller.speed) <= 0.005 ? nil : rate)
                }
            }
        }
    }

    // MARK: - Supabase Realtime Phoenix WebSocket Bridge

    private func connectSocket() async {
        guard let client else { return }
        tearDownSocket()
        socketGeneration &+= 1
        let generation = socketGeneration
        do {
            let plan = try await client.partySocketPlan()
            guard generation == socketGeneration, state != nil else { return }
            guard let url = URL(string: plan.wsUrl) else {
                handleSocketPlanFailure(
                    client: client,
                    generation: generation,
                    error: nil,
                    reason: "Invalid Realtime WebSocket URL."
                )
                return
            }
            errorMessage = nil
            let task = URLSession.shared.webSocketTask(with: url)
            self.socket = task
            task.resume()
            sendRawText(plan.joinFrame)

            receiveTask = Task { [weak self, weak task] in
                guard let task else { return }
                while !Task.isCancelled {
                    do {
                        let message = try await task.receive()
                        guard let self, !Task.isCancelled, self.socketGeneration == generation else { break }
                        self.reconnectAttempts = 0
                        self.errorMessage = nil
                        switch message {
                        case let .string(text):
                            let out = client.partyReceiveFrame(rawJson: text)
                            self.applyOutbound(out)
                            self.refreshState()
                        case let .data(data):
                            if let text = String(data: data, encoding: .utf8) {
                                let out = client.partyReceiveFrame(rawJson: text)
                                self.applyOutbound(out)
                                self.refreshState()
                            }
                        @unknown default:
                            break
                        }
                    } catch {
                        guard let self, !Task.isCancelled, self.socketGeneration == generation else { break }
                        let safeReason = CoreDiagnostics.redact(error.localizedDescription)
                        let out = client.partyTransportClosed(reason: safeReason)
                        self.applyOutbound(out)
                        self.refreshState()
                        break
                    }
                }
            }

            ensureTickLoop(client: client, generation: generation)
        } catch {
            guard generation == socketGeneration else { return }
            handleSocketPlanFailure(
                client: client,
                generation: generation,
                error: error,
                reason: error.localizedDescription
            )
        }
    }

    private static func isPermanentAuthOrConfigError(_ error: (any Error)?, reason: String) -> Bool {
        let lower = reason.lowercased()
        if lower.contains("sign in") || lower.contains("signed in")
            || lower.contains("not configured") || lower.contains("unconfigured")
            || lower.contains("select a profile") || lower.contains("active profile")
            || lower.contains("unauthorized") || lower.contains("invalid realtime websocket url")
            || lower.contains("not set up") || lower.contains("authentication")
            || lower.contains("session expired") {
            return true
        }
        if let coreErr = error as? CoreError, case .Unsupported = coreErr {
            return true
        }
        return false
    }

    private func handleSocketPlanFailure(
        client: PolarClient,
        generation: UInt64,
        error: (any Error)?,
        reason: String
    ) {
        let safeReason = CoreDiagnostics.redact(reason)
        let displayReason = reason == "Invalid Realtime WebSocket URL."
            ? PolarL10n.string("apple_player.invalidRealtimeUrl", defaultValue: "Invalid Realtime WebSocket URL.")
            : safeReason
        if Self.isPermanentAuthOrConfigError(error, reason: reason) {
            leaveParty()
            errorMessage = displayReason
            return
        }
        errorMessage = displayReason
        refreshState()
        guard state != nil else { return }
        let out = client.partyTransportClosed(reason: safeReason)
        applyOutbound(out)
        refreshState()
        if state != nil {
            ensureTickLoop(client: client, generation: generation)
            if !out.close && !reconnecting {
                scheduleReconnect()
            }
        }
    }

    private func ensureTickLoop(client: PolarClient, generation: UInt64) {
        tickTask?.cancel()
        tickTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(500))
                guard let self, !Task.isCancelled, self.socketGeneration == generation else { break }
                let hadTransientUI = self.state.map { !$0.notes.isEmpty || !$0.reactions.isEmpty } ?? false
                let out = client.partyTick()
                self.applyOutbound(out)
                if !out.frames.isEmpty || out.close || out.reconnect || hadTransientUI {
                    self.refreshState()
                }
            }
        }
    }

    private func scheduleReconnect() {
        guard !reconnecting, state != nil else { return }
        reconnecting = true
        reconnectAttempts += 1
        let exponent = min(reconnectAttempts - 1, 4)
        let delaySeconds = min(15.0, Double(1 << exponent))
        reconnectTask?.cancel()
        reconnectTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(delaySeconds))
            guard let self, !Task.isCancelled else { return }
            self.reconnecting = false
            if self.state != nil {
                await self.connectSocket()
            }
        }
    }

    private func applyOutbound(_ outbound: PartyOutboundFrames) {
        if outbound.close {
            detachAndCloseSocket(flushing: outbound.frames)
            return
        }
        for frame in outbound.frames {
            sendRawText(frame)
        }
        if outbound.reconnect && !reconnecting {
            scheduleReconnect()
        }
    }

    private func sendRawText(_ text: String) {
        guard let socket else { return }
        Self.sendWebSocketText(text, on: socket)
    }

    /// Invokes `URLSessionWebSocketTask.send` outside `@MainActor` isolation so URLSession's
    /// background completion queue never trips Swift 6's main-actor executor assertion.
    private nonisolated static func sendWebSocketText(_ text: String, on socket: URLSessionWebSocketTask) {
        socket.send(.string(text)) { _ in }
    }

    /// Flushes final outbound frames on a detached socket before closing it, bounded by a short timeout
    /// so a stalled network never keeps the socket open indefinitely.
    private nonisolated static func flushAndCloseWebSocket(
        _ socket: URLSessionWebSocketTask,
        frames: [String]
    ) async {
        await withTaskGroup(of: Void.self) { group in
            group.addTask {
                for frame in frames {
                    if Task.isCancelled { break }
                    do {
                        try await socket.send(.string(frame))
                    } catch {
                        break
                    }
                }
            }
            group.addTask {
                do {
                    try await Task.sleep(for: .milliseconds(1500))
                    socket.cancel(with: .normalClosure, reason: nil)
                } catch {
                    // Cancelled because flushing finished first.
                }
            }
            _ = await group.next()
            group.cancelAll()
        }
        socket.cancel(with: .normalClosure, reason: nil)
    }

    private func detachAndCloseSocket(flushing frames: [String], resetBackoff: Bool = true) {
        socketGeneration &+= 1
        reconnecting = false
        if resetBackoff {
            reconnectAttempts = 0
        }
        reconnectTask?.cancel()
        reconnectTask = nil
        receiveTask?.cancel()
        receiveTask = nil
        tickTask?.cancel()
        tickTask = nil
        guard let detached = socket else { return }
        socket = nil

        if frames.isEmpty {
            detached.cancel(with: .normalClosure, reason: nil)
        } else {
            Task.detached {
                await Self.flushAndCloseWebSocket(detached, frames: frames)
            }
        }
    }

    private func tearDownSocket() {
        detachAndCloseSocket(flushing: [], resetBackoff: false)
    }
}
