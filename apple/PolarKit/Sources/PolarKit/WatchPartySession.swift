import Foundation
import Observation
import PolarFFI

/// Native iOS/iPadOS Watch Party transport & state controller bridging Rust [`PolarClient`]
/// (`polar-party`) to Apple's built-in `URLSessionWebSocketTask` (zero third-party WebSocket deps).
@Observable
@MainActor
public final class WatchPartySession {
    public private(set) var state: PartySnapshot?
    public private(set) var exitNotice: PartyExitInfo?
    public var errorMessage: String?

    private weak var client: PolarClient?
    private var socket: URLSessionWebSocketTask?
    private var socketGeneration: UInt64 = 0
    private var receiveTask: Task<Void, Never>?
    private var tickTask: Task<Void, Never>?
    private var reconnectTask: Task<Void, Never>?
    private var followerTask: Task<Void, Never>?
    private weak var attachedController: PolarPlayerController?
    private var attachedVideoId: String?
    private var lastReportedPaused: Bool?
    private var lastObservedPosition: Double = 0
    private var lastPositionReportAt: Date = .distantPast
    private var lastRemoteActionAt: Date = .distantPast
    private var lastResyncCount: UInt64 = 0
    private var reconnecting = false
    private var reconnectAttempts = 0

    public init(client: PolarClient? = nil) {
        self.client = client
    }

    public func bind(client: PolarClient?) {
        self.client = client
        refreshState()
    }

    public func refreshState() {
        guard let client else {
            state = nil
            exitNotice = nil
            return
        }
        state = client.partyState()
        exitNotice = client.partyExit()
    }

    public var isInParty: Bool { state != nil }

    public func inviteShareURL(code: String) -> URL {
        URL(string: "https://getpolar.app/party/?t=\(normalizePartyCode(input: code))")!
    }

    public func deepLinkURL(code: String) -> URL {
        URL(string: "polarity://party/\(normalizePartyCode(input: code))")!
    }

    // MARK: - Room Lifecycle

    @discardableResult
    public func startParty(media: PartyMediaInfo, position: Double, paused: Bool) async -> String? {
        guard let client else {
            errorMessage = "Core is unavailable."
            return nil
        }
        errorMessage = nil
        reconnectAttempts = 0
        let started = client.partyStart(media: media, position: position, paused: paused)
        applyOutbound(started.outbound)
        refreshState()
        await connectSocket()
        return started.code
    }

    public func joinParty(code: String) async {
        guard let client else {
            errorMessage = "Core is unavailable."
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
            errorMessage = error.localizedDescription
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
        client?.partyLog(about: ["Platform: tvOS/SwiftUI"]) ?? "Not in a watch party."
        #else
        client?.partyLog(about: ["Platform: iOS/SwiftUI"]) ?? "Not in a watch party."
        #endif
    }

    // MARK: - Player Follower Attachment

    public func attachPlayer(_ controller: PolarPlayerController, videoId: String) {
        guard let client else { return }
        detachPlayer()
        attachedController = controller
        attachedVideoId = videoId
        lastReportedPaused = controller.paused
        lastObservedPosition = controller.position
        lastResyncCount = state?.resync ?? 0
        client.partyFollowerAttach(videoId: videoId)
        applyOutbound(client.partySetAway(away: false))
        applyOutbound(client.partySetWaiting(waiting: controller.duration <= 0 && controller.buffering))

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
            applyOutbound(client.partySetAway(away: true))
        }
        attachedController = nil
        attachedVideoId = nil
        lastReportedPaused = nil
    }

    private func stepFollower() {
        guard let client, let controller = attachedController, let videoId = attachedVideoId, state != nil else {
            return
        }
        let snap = snapshot(for: controller)

        // Report local play/pause toggle or significant manual seek to the follower first,
        // suppressing echo briefly right after applying remote follower actions.
        let suppressEcho = Date().timeIntervalSince(lastRemoteActionAt) < 0.65
        if let prevPaused = lastReportedPaused, prevPaused != snap.paused {
            lastReportedPaused = snap.paused
            if !suppressEcho {
                applyOutbound(client.partyFollowerOnPlayPause(engine: snap))
            }
        } else {
            lastReportedPaused = snap.paused
        }

        if abs(snap.currentTime - lastObservedPosition) > 2.2 {
            if !suppressEcho {
                client.partyFollowerOnSeeking(engine: snap)
            }
        }
        lastObservedPosition = snap.currentTime

        if let currentResync = state?.resync, currentResync != lastResyncCount {
            lastResyncCount = currentResync
            let jumpActions = client.partyFollowerJump(engine: snap)
            applyFollowerActions(jumpActions, to: controller)
        }

        // Clear initial loading wait once frames begin playing.
        if snap.started && !snap.buffering {
            applyOutbound(client.partySetWaiting(waiting: false))
        }
        applyOutbound(client.partySetBuffering(buffering: snap.started && snap.buffering))

        let step = client.partyFollowerTick(engine: snap)
        applyFollowerActions(step.actions, to: controller)
        applyOutbound(step.outbound)

        // Periodically report playback position for "X s behind" indicators.
        let now = Date()
        if now.timeIntervalSince(lastPositionReportAt) >= 4.0 {
            lastPositionReportAt = now
            applyOutbound(
                client.partyReportPosition(
                    videoId: videoId,
                    position: snap.currentTime,
                    paused: snap.paused,
                    stalled: snap.started && snap.buffering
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
        lastRemoteActionAt = Date()
        for action in actions {
            switch action {
            case .play:
                if controller.paused {
                    controller.setPaused(false)
                }
                lastReportedPaused = false
            case .pause:
                if !controller.paused {
                    controller.setPaused(true)
                }
                lastReportedPaused = true
            case let .seek(position):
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
                        let out = client.partyTransportClosed(reason: error.localizedDescription)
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
                reason: error.localizedDescription
            )
        }
    }

    private func handleSocketPlanFailure(client: PolarClient, generation: UInt64, reason: String) {
        errorMessage = reason
        refreshState()
        guard state != nil else { return }
        let out = client.partyTransportClosed(reason: reason)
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
                let out = client.partyTick()
                self.applyOutbound(out)
                self.refreshState()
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
