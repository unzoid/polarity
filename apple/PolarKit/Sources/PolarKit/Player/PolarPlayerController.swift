import AVFoundation
import AVKit
import Foundation
import Observation
import PolarFFI
import PolarPlayerObjC
import UIKit

/// Native `UIView` backed by `AVPlayerLayer` for clean fallback when `Libmpv.framework` isn't bundled.
final class AVFallbackSurfaceView: UIView {
    override class var layerClass: AnyClass { AVPlayerLayer.self }

    var playerLayer: AVPlayerLayer {
        layer as! AVPlayerLayer
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .black
        isUserInteractionEnabled = false
        playerLayer.videoGravity = .resizeAspect
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not from a storyboard")
    }
}

/// Bridges `PolarMpvEngineDelegate` Objective-C callbacks onto `@MainActor` cleanly under Swift 6.
private final class MpvDelegateProxy: NSObject, PolarMpvEngineDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private weak var owner: PolarPlayerController?

    func attach(_ controller: PolarPlayerController) {
        lock.lock()
        owner = controller
        lock.unlock()
    }

    private func withOwner(_ block: @escaping @MainActor (PolarPlayerController) -> Void) {
        lock.lock()
        let target = owner
        lock.unlock()
        guard let target else { return }
        // `PolarMpvEngine` dispatches delegate callbacks onto `dispatch_get_main_queue()`.
        // Delivering inline on MainActor avoids an extra async hop that could interleave across
        // synchronous `loadURL` / `stop` generation changes.
        if Thread.isMainThread {
            MainActor.assumeIsolated { block(target) }
        } else {
            Task { @MainActor in block(target) }
        }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didUpdatePosition position: Double) {
        withOwner { $0.handlePosition(position) }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didUpdateDuration duration: Double) {
        withOwner { $0.handleDuration(duration) }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didUpdatePaused paused: Bool) {
        withOwner { $0.handlePaused(paused) }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didUpdateBuffering buffering: Bool) {
        withOwner { $0.handleBuffering(buffering) }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didUpdateTrackListJSON json: String) {
        withOwner { $0.handleTrackListJSON(json) }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didUpdateBufferedPosition bufferedPosition: Double) {
        withOwner { $0.handleBufferedPosition(bufferedPosition) }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didUpdateChapterListJSON json: String) {
        withOwner { $0.handleChapterListJSON(json) }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didUpdateSeeking seeking: Bool) {
        withOwner { $0.handleSeeking(seeking) }
    }

    func mpvEngineDidLoadFile(_ engine: PolarMpvEngine) {
        withOwner { $0.handleLoaded() }
    }

    func mpvEngineDidReachEOF(_ engine: PolarMpvEngine) {
        withOwner { $0.handleEOF() }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didFailWithMessage message: String) {
        withOwner { $0.handleEngineFailure(message) }
    }
}

/// Bridges `AVPictureInPictureControllerDelegate` callbacks onto `@MainActor`.
private final class PiPDelegateProxy: NSObject, AVPictureInPictureControllerDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private weak var owner: PolarPlayerController?

    func attach(_ controller: PolarPlayerController) {
        lock.lock()
        owner = controller
        lock.unlock()
    }

    private func withOwner(_ block: @escaping @MainActor (PolarPlayerController) -> Void) {
        lock.lock()
        let target = owner
        lock.unlock()
        guard let target else { return }
        if Thread.isMainThread {
            MainActor.assumeIsolated { block(target) }
        } else {
            Task { @MainActor in block(target) }
        }
    }

    func pictureInPictureControllerDidStartPictureInPicture(_ pictureInPictureController: AVPictureInPictureController) {
        withOwner { $0.handlePiPStateChanged(active: true) }
    }

    func pictureInPictureControllerDidStopPictureInPicture(_ pictureInPictureController: AVPictureInPictureController) {
        withOwner { $0.handlePiPStateChanged(active: false) }
    }

    func pictureInPictureController(
        _ pictureInPictureController: AVPictureInPictureController,
        failedToStartPictureInPictureWithError error: any Error
    ) {
        withOwner { $0.handlePiPStateChanged(active: false) }
    }

    func pictureInPictureController(
        _ pictureInPictureController: AVPictureInPictureController,
        restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completionHandler: @escaping (Bool) -> Void
    ) {
        completionHandler(true)
    }
}

/// Bridges non-Sendable AVPlayer teardown objects to main-thread cleanup on `deinit`.
private struct ControllerAVTeardownBox: @unchecked Sendable {
    let player: AVPlayer?
    let timeObserver: Any?
    let endObserver: NSObjectProtocol?
    let failObserver: NSObjectProtocol?
    let statusObservation: NSKeyValueObservation?
    let pipController: AVPictureInPictureController?
}

/// Thread-safe teardown box so `PolarPlayerController.deinit` cancels background tasks and cleans up
/// `AVPlayer` observers/PiP even if a controller is released without calling `close()`.
private final class ControllerTeardownState: @unchecked Sendable {
    private let lock = NSLock()
    private var tasks: [String: Task<Void, Never>] = [:]
    private var avPlayer: AVPlayer?
    private var avTimeObserver: Any?
    private var avEndObserver: NSObjectProtocol?
    private var avFailObserver: NSObjectProtocol?
    private var avStatusObservation: NSKeyValueObservation?
    private var pipController: AVPictureInPictureController?

    func setTask(_ key: String, _ task: Task<Void, Never>?) {
        lock.lock()
        let previous = tasks[key]
        tasks[key] = task
        lock.unlock()
        previous?.cancel()
    }

    func setAVResources(
        player: AVPlayer?,
        timeObserver: Any?,
        endObserver: NSObjectProtocol?,
        failObserver: NSObjectProtocol?,
        statusObservation: NSKeyValueObservation?,
        pipController: AVPictureInPictureController?
    ) {
        lock.lock()
        self.avPlayer = player
        self.avTimeObserver = timeObserver
        self.avEndObserver = endObserver
        self.avFailObserver = failObserver
        self.avStatusObservation = statusObservation
        self.pipController = pipController
        lock.unlock()
    }

    func teardownFromDeinit() {
        lock.lock()
        let running = Array(tasks.values)
        tasks.removeAll()
        let box = ControllerAVTeardownBox(
            player: avPlayer,
            timeObserver: avTimeObserver,
            endObserver: avEndObserver,
            failObserver: avFailObserver,
            statusObservation: avStatusObservation,
            pipController: pipController
        )
        avPlayer = nil
        avTimeObserver = nil
        avEndObserver = nil
        avFailObserver = nil
        avStatusObservation = nil
        pipController = nil
        lock.unlock()

        for task in running {
            task.cancel()
        }
        box.statusObservation?.invalidate()
        if let end = box.endObserver {
            NotificationCenter.default.removeObserver(end)
        }
        if let fail = box.failObserver {
            NotificationCenter.default.removeObserver(fail)
        }
        guard box.player != nil || box.timeObserver != nil || box.pipController != nil else { return }
        let finishOnMain: @MainActor @Sendable () -> Void = {
            if let obs = box.timeObserver, let player = box.player {
                player.removeTimeObserver(obs)
            }
            box.player?.pause()
            box.pipController?.delegate = nil
        }
        if Thread.isMainThread {
            MainActor.assumeIsolated { finishOnMain() }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated { finishOnMain() }
            }
        }
    }
}

/// Unified `@Observable` player controller driving `PolarMpvEngine` (LGPL `libmpv` loaded via `dlopen`)
/// with automatic `AVPlayer` fallback, Rust stream probing, skip segments, seek preview sprites,
/// subtitle add-ons, `crates/player::Tune` presets, Apple media session & PiP controls,
/// sleep timer, stats telemetry, and 5-second progress auto-save.
@Observable
@MainActor
public final class PolarPlayerController {
    public private(set) var engineKind: PlaybackEngineKind = .avPlayer
    public private(set) var position: Double = 0
    public private(set) var duration: Double = 0
    public private(set) var bufferedPosition: Double = 0
    public private(set) var paused: Bool = false
    public private(set) var buffering: Bool = true
    public private(set) var isSeeking: Bool = false
    public private(set) var loaded: Bool = false
    public private(set) var ended: Bool = false
    public private(set) var errorMessage: String?
    public private(set) var startupStage: String = ""
    /// User-facing status shown during automatic failover (e.g. "Trying next source…"), nil once loaded.
    public private(set) var failoverStatus: String?
    /// The currently active stream source (updates automatically if failover advances to a backup candidate).
    public private(set) var activeSource: Source?

    public private(set) var tracks: [PlaybackTrack] = []
    public private(set) var chapters: [PlaybackChapter] = []
    public private(set) var externalSubtitles: [SubtitleTrack] = []
    public private(set) var selectedExternalSubtitleURL: String?
    public private(set) var skipSegments: SkipSegments?
    public private(set) var mergedSkipSegments: SkipSegments?
    public private(set) var activeSkip: SkipSegmentHit?
    public private(set) var lastAutoSkipNotice: String?
    public private(set) var seekPreviews: SeekPreviewTrack?
    public private(set) var upNextRemaining: Int?

    public private(set) var isPiPSupported: Bool = false
    public private(set) var isPiPActive: Bool = false

    public private(set) var sleepTimerChoice: SleepTimerChoice = .off
    public private(set) var sleepTimerRemainingSeconds: Int?
    public private(set) var sleepTimerEnded: Bool = false

    public var speed: Double = 1.0
    public var volume: Double = 100.0
    public var subtitleAppearance = SubtitleAppearance()
    public var tune = PlayerTuneState.loadSaved()
    /// What Settings asks of playback (set before `start`).
    public var preferences = PlayerPreferences()
    /// Called when Lock Screen / Control Center requests the next episode.
    public var onRequestNextEpisode: (() -> Void)?

    /// Segments already skipped by themselves this file (each once, so seeking back into one plays it).
    private var autoSkipped: Set<Double> = []
    /// The tracks were chosen by language for this file (once, so the user's own picks stand).
    private var tracksChosen = false
    /// Intended spoken audio language after async track selection so foreign-only external subtitle
    /// selection doesn't read stale pre-switch `tracks`.
    private var intendedAudioLanguage: String?
    /// Prevents Up Next from restarting after the viewer explicitly pressed Cancel.
    private var upNextDismissed = false
    /// Active hold-to-2x temporary override speed (does not overwrite user's saved `speed`).
    private var temporarySpeed: Double?
    /// Guard against stale pre-seek `time-pos` reports causing scrubber jump-back.
    private var seekTarget: Double?
    private var seekIssuedAt: ContinuousClock.Instant?
    private let seekStaleWindow: Duration = .milliseconds(1200)
    private let seekLandingTolerance: Double = 1.2

    public private(set) var activeRequest: PlaybackSessionRequest?
    public private(set) var videoSurfaceView: UIView

    private var mpvEngine: PolarMpvEngine?
    private let mpvProxy = MpvDelegateProxy()
    private var avPlayer: AVPlayer?
    private var avTimeObserver: Any?
    private var avEndObserver: NSObjectProtocol?
    private var avFailObserver: NSObjectProtocol?
    private var avStatusObservation: NSKeyValueObservation?
    private var avAudioOptions: [Int: AVMediaSelectionOption] = [:]
    private var avSubtitleOptions: [Int: AVMediaSelectionOption] = [:]
    private var avPreviewSeekInFlight = false
    private let avSurface = AVFallbackSurfaceView(frame: .zero)
    private var pipController: AVPictureInPictureController?
    private let pipProxy = PiPDelegateProxy()

    private weak var client: PolarClient?
    private let mediaSession = PolarPlayerMediaSession()
    private let teardownState = ControllerTeardownState()
    private var saveTask: Task<Void, Never>? {
        didSet { teardownState.setTask("save", saveTask) }
    }
    private var upNextTask: Task<Void, Never>? {
        didSet { teardownState.setTask("upNext", upNextTask) }
    }
    private var loadTask: Task<Void, Never>? {
        didSet { teardownState.setTask("load", loadTask) }
    }
    private var hydrationTask: Task<Void, Never>? {
        didSet { teardownState.setTask("hydration", hydrationTask) }
    }
    private var startupWatchdogTask: Task<Void, Never>? {
        didSet { teardownState.setTask("watchdog", startupWatchdogTask) }
    }
    private var previewTask: Task<Void, Never>? {
        didSet { teardownState.setTask("preview", previewTask) }
    }
    private var previewFetchedVideoId: String?
    private var avTrackLoadTask: Task<Void, Never>? {
        didSet { teardownState.setTask("avTracks", avTrackLoadTask) }
    }
    private var autoSkipNoticeTask: Task<Void, Never>? {
        didSet { teardownState.setTask("autoSkip", autoSkipNoticeTask) }
    }
    private var sleepTask: Task<Void, Never>? {
        didSet { teardownState.setTask("sleep", sleepTask) }
    }
    private var sleepDeadline: Date?
    private var sleepOriginalVolume: Double?
    private var closed = false

    // Candidate failover & startup safeguard state
    private var loadGeneration: UInt64 = 0
    private var activeEngineGeneration: UInt64 = 0
    private var remainingCandidates: [Source] = []
    private var failedAddonsInSession: Set<String> = []
    private var attemptedCount = 0
    private let maxFailoverAttempts = 8
    private var isAutoFailoverSession = false
    private var isCurrentSourceLocal = false
    private var requestedStartSeconds: Double = 0
    private var expectedRuntimeSeconds: Double?
    private var hydrationStartedForVideoId: String?

    public init(preferLibmpv: Bool = true, bundle: Bundle = .main) {
        self.videoSurfaceView = avSurface
        mpvProxy.attach(self)
        pipProxy.attach(self)

        if preferLibmpv, let mpvPath = PolarMpvEngine.bundledLibmpvPath(in: bundle) {
            var opts: [String: String] = [:]
            for option in playerOptions() {
                opts[option.name] = option.value
            }
            // Apply persisted Settings → Advanced → Video Engine defaults before mpv initializes.
            opts["hwdec"] = tune.hwdec ? "videotoolbox-copy" : "no"
            opts["cache-secs"] = "\(tune.bufferPreset.readAheadSeconds)"
            opts["demuxer-readahead-secs"] = "\(tune.bufferPreset.readAheadSeconds)"
            opts["demuxer-max-bytes"] = tune.bufferPreset.maxBytes
            do {
                let engine = try PolarMpvEngine(libmpvPath: mpvPath, options: opts, delegate: mpvProxy)
                self.mpvEngine = engine
                self.videoSurfaceView = engine.surfaceView
                self.engineKind = .libmpv
            } catch {
                self.engineKind = .avPlayer
                self.videoSurfaceView = avSurface
            }
        }

        if engineKind == .avPlayer {
            configureAVPictureInPicture()
        }

        wireMediaSession()
    }

    deinit {
        teardownState.teardownFromDeinit()
    }

    private func syncAVTeardownState() {
        teardownState.setAVResources(
            player: avPlayer,
            timeObserver: avTimeObserver,
            endObserver: avEndObserver,
            failObserver: avFailObserver,
            statusObservation: avStatusObservation,
            pipController: pipController
        )
    }

    /// Safely converts a finite `Double` to `Int` without trapping on `NaN`, `Infinity`, or overflow.
    private static func safeInt(_ value: Double) -> Int? {
        guard value.isFinite else { return nil }
        let rounded = value.rounded()
        let limit = 9_007_199_254_740_992.0 // 2^53, exact IEEE-754 integer bound
        guard rounded >= -limit, rounded <= limit else { return nil }
        return Int(rounded)
    }

    /// Safely converts a finite non-negative `Double` to `UInt64` without trapping.
    private static func safeUInt64(_ value: Double) -> UInt64? {
        guard value.isFinite, value >= 0 else { return nil }
        let rounded = value.rounded()
        let limit = 9_007_199_254_740_992.0 // 2^53
        guard rounded <= limit else { return nil }
        return UInt64(rounded)
    }

    /// Opens `request`. `fresh` is a new title or episode (resume preferences and the start speed apply); a
    /// switch to another source of the same video passes false and keeps its place exactly.
    public func start(request: PlaybackSessionRequest, client: PolarClient?, fresh: Bool = true) {
        let startAt: Double = {
            guard fresh else { return request.resumeAt }
            guard preferences.resume else { return 0 }
            return request.resumeAt > 0 ? max(0, request.resumeAt - preferences.resumeRewind) : 0
        }()
        autoSkipped = []
        tracksChosen = false
        intendedAudioLanguage = nil
        upNextDismissed = false
        temporarySpeed = nil
        seekTarget = nil
        seekIssuedAt = nil
        upNextTask?.cancel()
        upNextTask = nil
        previewTask?.cancel()
        previewTask = nil
        previewFetchedVideoId = nil
        if fresh, abs(speed - preferences.startSpeed) > 0.001 {
            speed = min(max(preferences.startSpeed, 0.25), 3.0)
        }
        self.client = client
        self.activeRequest = request
        self.activeSource = request.source
        self.closed = false
        self.errorMessage = nil
        self.failoverStatus = nil
        self.ended = false
        self.loaded = false
        self.buffering = true
        self.isSeeking = false
        self.position = startAt
        self.duration = 0
        self.bufferedPosition = 0
        self.tracks = []
        self.chapters = []
        self.externalSubtitles = []
        self.selectedExternalSubtitleURL = nil
        self.skipSegments = nil
        self.mergedSkipSegments = nil
        self.activeSkip = nil
        self.seekPreviews = nil
        self.upNextRemaining = nil
        self.startupStage = "Preparing"

        self.requestedStartSeconds = startAt
        self.expectedRuntimeSeconds = request.runtimeSec
        self.failedAddonsInSession = []
        self.attemptedCount = 0
        self.hydrationTask?.cancel()
        self.hydrationTask = nil
        self.hydrationStartedForVideoId = nil

        // Seed failover queue (deduped against primary source).
        var extras: [Source] = []
        var seen: Set<String> = [request.source.url]
        for cand in request.candidates where !cand.url.isEmpty && seen.insert(cand.url).inserted {
            extras.append(cand)
        }
        self.remainingCandidates = extras
        self.isAutoFailoverSession = !extras.isEmpty

        mediaSession.configureSkipInterval(preferences.seekStep)
        mediaSession.activate()
        updateNowPlaying()
        startProgressAutoSave()

        beginCandidateAttempt(source: request.source, baseRequest: request, startAt: startAt)
    }

    private func beginCandidateAttempt(source: Source, baseRequest: PlaybackSessionRequest, startAt: Double) {
        loadGeneration &+= 1
        activeEngineGeneration = 0
        // Stop any active playback immediately so old audio/video never plays behind probing/errors.
        mpvEngine?.stop()
        teardownAVPlayer()
        let gen = loadGeneration
        loadTask?.cancel()
        startupWatchdogTask?.cancel()
        startupWatchdogTask = nil

        attemptedCount += 1
        let currentReq = baseRequest.withSource(source, resumeAt: startAt)
        self.activeRequest = currentReq
        self.activeSource = source
        self.errorMessage = nil
        self.ended = false
        self.loaded = false
        self.buffering = true
        self.position = startAt
        self.duration = 0
        self.bufferedPosition = 0
        self.tracks = []
        self.chapters = []
        self.tracksChosen = false
        self.intendedAudioLanguage = nil

        let isLocalFile = source.url.hasPrefix("file://") || source.url.hasPrefix("/")
        self.isCurrentSourceLocal = isLocalFile

        let clientRef = self.client
        loadTask = Task { [weak self] in
            guard let self else { return }
            let finalURL: String
            if !isLocalFile, let clientRef {
                do {
                    self.startupStage = "Probing"
                    finalURL = try await clientRef.probeStream(
                        url: source.url,
                        headers: source.headers,
                        probeId: UInt32(self.attemptedCount),
                        isUserLink: false
                    )
                } catch {
                    guard !Task.isCancelled, !self.closed, self.loadGeneration == gen else { return }
                    let reason = Self.cleanProbeError(error)
                    if self.failoverFromCurrentSource(reason: reason) {
                        return
                    }
                    self.handleFailure(reason)
                    return
                }
            } else {
                finalURL = source.url
            }
            guard !Task.isCancelled, !self.closed, self.loadGeneration == gen else { return }

            self.startupStage = "Connecting"
            self.armStartupWatchdog(generation: gen, isLocalFile: isLocalFile)
            self.openStream(url: finalURL, headers: source.headers, startSeconds: startAt, generation: gen)
            self.applySubtitlePreferences()
            if abs(self.speed - 1) > 0.001 { self.setSpeed(self.speed) }

            // Hydrate skip segments & external subtitles once per video in a dedicated task
            // that survives candidate failover.
            self.hydrateMetadataIfNeeded(for: currentReq, isLocalFile: isLocalFile, client: clientRef)
        }
    }

    private func hydrateMetadataIfNeeded(for request: PlaybackSessionRequest, isLocalFile: Bool, client: PolarClient?) {
        guard !isLocalFile, let client, hydrationStartedForVideoId != request.videoId else { return }
        hydrationStartedForVideoId = request.videoId
        hydrationTask?.cancel()
        let videoId = request.videoId
        let kind = request.card.kind
        hydrationTask = Task { [weak self] in
            async let segsTask = try? client.skipSegments(videoId: videoId)
            async let subsTask = client.subtitles(kind: kind, videoId: videoId)
            let (segs, subs) = await (segsTask, subsTask)
            guard let self, !Task.isCancelled, !self.closed, self.activeRequest?.videoId == videoId else { return }
            self.skipSegments = segs
            self.rebuildMergedSkipSegments()
            self.externalSubtitles = subs
            self.chooseExternalSubtitleIfNeeded()
        }
    }

    private func armStartupWatchdog(generation: UInt64, isLocalFile: Bool) {
        startupWatchdogTask?.cancel()
        guard !isLocalFile, !remainingCandidates.isEmpty else { return }
        startupWatchdogTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(15))
            guard let self, !Task.isCancelled, !self.closed, self.loadGeneration == generation, !self.loaded else { return }
            if !self.failoverFromCurrentSource(reason: "This source took too long to start.") {
                self.handleFailure("This source took too long to start.")
            }
        }
    }

    /// Records the current source's failure and advances to the next candidate (prioritizing a different add-on).
    /// Returns `true` if failover started a new candidate, or `false` if no fallback candidates remain.
    @discardableResult
    private func failoverFromCurrentSource(reason: String) -> Bool {
        if let bad = activeSource {
            SourceReliabilityTracker.shared.recordFailure(source: bad)
            let addon = bad.addon.trimmingCharacters(in: .whitespacesAndNewlines)
            if !addon.isEmpty {
                failedAddonsInSession.insert(addon)
            }
        }

        guard isAutoFailoverSession,
              attemptedCount < maxFailoverAttempts,
              !remainingCandidates.isEmpty,
              let baseReq = activeRequest
        else {
            return false
        }

        // Stop any active playback from the rejected candidate immediately so no error audio/video
        // or stale engine callbacks leak into the next candidate.
        activeEngineGeneration = 0
        mpvEngine?.stop()
        teardownAVPlayer()

        let nextIdx = SourceAutoPickPlanner.nextCrossAddonIndex(
            in: remainingCandidates,
            failedAddons: failedAddonsInSession
        )
        let nextSource = remainingCandidates.remove(at: nextIdx)
        self.failoverStatus = "Trying next source…"
        beginCandidateAttempt(source: nextSource, baseRequest: baseReq, startAt: requestedStartSeconds)
        return true
    }

    private func isSuspectedPlaceholderClip(duration: Double) -> Bool {
        guard isAutoFailoverSession,
              !isCurrentSourceLocal,
              !remainingCandidates.isEmpty,
              duration > 0,
              duration < 45
        else { return false }
        if let expected = expectedRuntimeSeconds, expected >= 300 {
            return true
        }
        if requestedStartSeconds > duration + 10 {
            return true
        }
        return false
    }

    private static func cleanProbeError(_ error: Error) -> String {
        let raw = error.localizedDescription.trimmingCharacters(in: .whitespacesAndNewlines)
        if !raw.isEmpty {
            return raw
        }
        return "This source isn't ready right now."
    }

    public func switchSource(_ source: Source) {
        guard let current = activeRequest else { return }
        let updated = PlaybackSessionRequest(
            card: current.card,
            videoId: current.videoId,
            subtitle: current.subtitle,
            season: current.season,
            episode: current.episode,
            episodeTitle: current.episodeTitle,
            source: source,
            resumeAt: max(0, position),
            episodes: current.episodes,
            isAnime: current.isAnime
        )
        start(request: updated, client: client, fresh: false)
    }

    public func retryCurrentSource() {
        guard let current = activeRequest else { return }
        let retryReq = PlaybackSessionRequest(
            card: current.card,
            videoId: current.videoId,
            subtitle: current.subtitle,
            season: current.season,
            episode: current.episode,
            episodeTitle: current.episodeTitle,
            source: current.source,
            resumeAt: max(0, position),
            episodes: current.episodes,
            isAnime: current.isAnime
        )
        start(request: retryReq, client: client, fresh: false)
    }

    // MARK: Controls

    public func togglePause() {
        setPaused(!paused)
    }

    public func setPaused(_ shouldPause: Bool) {
        if let mpvEngine {
            mpvEngine.setPaused(shouldPause)
        } else if let avPlayer {
            if shouldPause {
                avPlayer.pause()
            } else {
                avPlayer.play()
                avPlayer.rate = Float(effectiveSpeed)
            }
            paused = shouldPause
            updateNowPlaying()
        }
        if shouldPause {
            saveProgressNow()
        }
    }

    public func seek(by seconds: Double) {
        guard seconds.isFinite else { return }
        let target = max(0, duration > 0 ? min(duration, position + seconds) : position + seconds)
        seek(to: target)
    }

    public func seek(to seconds: Double) {
        guard seconds.isFinite else { return }
        let clamped = max(0, duration > 0 ? min(duration, seconds) : seconds)
        if ended, duration > 0, clamped < duration - 0.5 {
            ended = false
        }
        seekTarget = clamped
        seekIssuedAt = ContinuousClock.now
        position = clamped
        if let mpvEngine {
            mpvEngine.seekAbsolute(clamped)
        } else if let avPlayer {
            let time = CMTime(seconds: clamped, preferredTimescale: 600)
            Self.seekAVPlayer(avPlayer, to: time) { [weak self] _ in
                Task { @MainActor in
                    guard let self, self.seekTarget == clamped else { return }
                    self.seekTarget = nil
                    self.seekIssuedAt = nil
                }
            }
        }
        refreshDynamicOverlays()
        updateNowPlaying()
    }

    /// Lightweight keyframe seek for live video frame previewing during horizontal thumb-swipe scrubbing.
    public func seekPreview(to seconds: Double) {
        guard seconds.isFinite else { return }
        let clamped = max(0, duration > 0 ? min(duration, seconds) : seconds)
        seekTarget = clamped
        seekIssuedAt = ContinuousClock.now
        if let mpvEngine {
            mpvEngine.seekKeyframe(clamped)
        } else if let avPlayer, !avPreviewSeekInFlight {
            avPreviewSeekInFlight = true
            let time = CMTime(seconds: clamped, preferredTimescale: 600)
            Self.seekAVPlayerKeyframe(avPlayer, to: time) { [weak self] _ in
                Task { @MainActor in
                    self?.avPreviewSeekInFlight = false
                }
            }
        }
    }

    public var effectiveSpeed: Double {
        temporarySpeed ?? speed
    }

    public func setSpeed(_ newSpeed: Double) {
        guard newSpeed.isFinite else { return }
        let clamped = min(max(newSpeed, 0.25), 3.0)
        speed = clamped
        applyPlaybackRate(effectiveSpeed)
        updateNowPlaying()
    }

    /// Temporarily overrides playback rate (e.g. hold-to-2x) without changing the viewer's base speed.
    public func setTemporarySpeed(_ override: Double?) {
        if let override, !override.isFinite { return }
        temporarySpeed = override.map { min(max($0, 0.25), 3.0) }
        applyPlaybackRate(effectiveSpeed)
        updateNowPlaying()
    }

    private func applyPlaybackRate(_ rate: Double) {
        if let mpvEngine {
            mpvEngine.setSpeed(rate)
        } else if let avPlayer, !paused {
            avPlayer.rate = Float(rate)
        }
    }

    public func setVolume(_ newVolume: Double) {
        guard newVolume.isFinite else { return }
        let clamped = min(max(newVolume, 0), 150)
        volume = clamped
        if sleepOriginalVolume != nil {
            sleepOriginalVolume = clamped
        }
        applyEngineVolume(clamped)
    }

    private func applyEngineVolume(_ level: Double) {
        if let mpvEngine {
            mpvEngine.setVolume(level)
        } else if let avPlayer {
            avPlayer.volume = Float(min(max(level / 100.0, 0.0), 1.0))
        }
    }

    public func selectAudioTrack(_ track: PlaybackTrack?) {
        intendedAudioLanguage = PlayerPreferences.base(track?.lang)
        if let mpvEngine {
            mpvEngine.selectAudioTrack(track?.id ?? 0)
        } else if let item = avPlayer?.currentItem {
            Task { @MainActor [weak self] in
                guard let self,
                      let group = try? await item.asset.loadMediaSelectionGroup(for: .audible)
                else { return }
                if let track, let option = self.avAudioOptions[track.id] {
                    item.select(option, in: group)
                } else {
                    item.select(nil, in: group)
                }
                await self.refreshAVPlayerTracks(for: item)
            }
        }
    }

    public func selectSubtitleTrack(_ track: PlaybackTrack?) {
        if track == nil || track?.isExternal == false {
            selectedExternalSubtitleURL = nil
        } else if let ext = track?.externalFilename {
            selectedExternalSubtitleURL = ext
        }
        if let mpvEngine {
            mpvEngine.selectSubtitleTrack(track?.id ?? 0)
        } else if let item = avPlayer?.currentItem {
            Task { @MainActor [weak self] in
                guard let self,
                      let group = try? await item.asset.loadMediaSelectionGroup(for: .legible)
                else { return }
                if let track, let option = self.avSubtitleOptions[track.id] {
                    item.select(option, in: group)
                } else {
                    item.select(nil, in: group)
                }
                await self.refreshAVPlayerTracks(for: item)
            }
        }
    }

    public func selectExternalSubtitle(_ sub: SubtitleTrack) {
        selectedExternalSubtitleURL = sub.url
        mpvEngine?.addSubtitleURL(sub.url)
    }

    public func applySubtitleAppearance(_ appearance: SubtitleAppearance) {
        subtitleAppearance = appearance
        guard let mpvEngine else { return }
        mpvEngine.setProperty("sub-scale", value: String(format: "%.2f", appearance.scale))
        mpvEngine.setProperty("sub-delay", value: String(format: "%.2f", appearance.delaySeconds))
        mpvEngine.setProperty("sub-pos", value: "\(appearance.verticalPosition)")
    }

    public func applyTune(_ next: PlayerTuneState) {
        var resolved = next
        if resolved.zoomFill != tune.zoomFill {
            resolved.aspectMode = resolved.zoomFill ? .fill : (resolved.aspectMode == .fill ? .auto : resolved.aspectMode)
        } else if resolved.aspectMode != tune.aspectMode {
            resolved.zoomFill = (resolved.aspectMode == .fill)
        }
        tune = resolved
        resolved.save()

        let activeChannels = UInt8(min(max(tracks.first(where: { $0.kind == "audio" && $0.selected })?.channels ?? 2, 1), 8))
        if let mpvEngine {
            for opt in tuneOptions(tune: resolved.asRustTune(audioChannels: activeChannels)) {
                mpvEngine.setProperty(opt.name, value: opt.value)
            }
            applyMpvAspectMode(resolved.aspectMode, engine: mpvEngine)
            mpvEngine.setProperty("deinterlace", value: resolved.deinterlace ? "yes" : "no")
            applyMpvHdrMode(resolved.hdrMode, engine: mpvEngine)
            mpvEngine.setProperty("demuxer-readahead-secs", value: "\(resolved.bufferPreset.readAheadSeconds)")
            mpvEngine.setProperty("demuxer-max-bytes", value: resolved.bufferPreset.maxBytes)
            mpvEngine.setProperty("audio-delay", value: String(format: "%.3f", resolved.audioDelaySeconds))
        } else {
            switch resolved.aspectMode {
            case .fill:
                avSurface.playerLayer.videoGravity = .resizeAspectFill
            case .stretch:
                avSurface.playerLayer.videoGravity = .resize
            default:
                avSurface.playerLayer.videoGravity = .resizeAspect
            }
        }
    }

    private func applyMpvAspectMode(_ mode: VideoAspectMode, engine: PolarMpvEngine) {
        switch mode {
        case .auto, .fit:
            engine.setProperty("keepaspect", value: "yes")
            engine.setProperty("video-aspect-override", value: "-1")
            engine.setProperty("panscan", value: "0")
            engine.setVideoZoom(0)
        case .fill:
            engine.setProperty("keepaspect", value: "yes")
            engine.setProperty("video-aspect-override", value: "-1")
            engine.setProperty("panscan", value: "1.0")
            engine.setVideoZoom(0)
        case .ratio16x9:
            engine.setProperty("keepaspect", value: "yes")
            engine.setProperty("video-aspect-override", value: "16:9")
            engine.setProperty("panscan", value: "0")
            engine.setVideoZoom(0)
        case .ratio4x3:
            engine.setProperty("keepaspect", value: "yes")
            engine.setProperty("video-aspect-override", value: "4:3")
            engine.setProperty("panscan", value: "0")
            engine.setVideoZoom(0)
        case .ratio21x9:
            engine.setProperty("keepaspect", value: "yes")
            engine.setProperty("video-aspect-override", value: "21:9")
            engine.setProperty("panscan", value: "0")
            engine.setVideoZoom(0)
        case .stretch:
            engine.setProperty("keepaspect", value: "no")
            engine.setProperty("video-aspect-override", value: "-1")
            engine.setProperty("panscan", value: "0")
            engine.setVideoZoom(0)
        }
    }

    private func applyMpvHdrMode(_ mode: VideoHdrMode, engine: PolarMpvEngine) {
        switch mode {
        case .auto:
            engine.setProperty("target-colorspace-hint", value: "auto")
            engine.setProperty("hdr-compute-peak", value: "no")
            engine.setProperty("tone-mapping", value: "auto")
        case .hdr:
            engine.setProperty("target-colorspace-hint", value: "yes")
            engine.setProperty("hdr-compute-peak", value: "no")
            engine.setProperty("tone-mapping", value: "auto")
        case .sdr:
            engine.setProperty("target-colorspace-hint", value: "no")
            engine.setProperty("hdr-compute-peak", value: "auto")
            engine.setProperty("tone-mapping", value: "spline")
        }
    }

    public func togglePictureInPicture() {
        guard let pipController, isPiPSupported else { return }
        if pipController.isPictureInPictureActive {
            pipController.stopPictureInPicture()
        } else {
            pipController.startPictureInPicture()
        }
    }

    public func skipActiveSegment() {
        guard let hit = activeSkip else { return }
        seek(to: hit.endSeconds + 0.05)
        activeSkip = nil
    }

    public func cancelUpNext() {
        upNextDismissed = true
        upNextTask?.cancel()
        upNextTask = nil
        upNextRemaining = nil
    }

    // MARK: Sleep Timer

    public func setSleepTimer(_ choice: SleepTimerChoice) {
        sleepTask?.cancel()
        sleepTask = nil
        restoreSleepVolumeIfNeeded()
        sleepTimerChoice = choice
        sleepTimerEnded = false

        switch choice {
        case .off:
            sleepDeadline = nil
            sleepTimerRemainingSeconds = nil
        case .endOfEpisode:
            sleepDeadline = nil
            sleepTimerRemainingSeconds = (duration.isFinite && position.isFinite && duration > position)
                ? Self.safeInt((duration - position) / max(effectiveSpeed, 0.25))
                : nil
            startSleepMonitor()
        default:
            if let secs = choice.durationSeconds {
                sleepDeadline = Date().addingTimeInterval(secs)
                sleepTimerRemainingSeconds = Int(secs)
                startSleepMonitor()
            }
        }
    }

    public func extendSleepTimer() {
        let base = Double(sleepTimerRemainingSeconds ?? 0)
        sleepTimerChoice = .minutes15
        sleepTimerEnded = false
        restoreSleepVolumeIfNeeded()
        sleepDeadline = Date().addingTimeInterval(base + 15 * 60)
        sleepTimerRemainingSeconds = Int(base + 15 * 60)
        startSleepMonitor()
    }

    public func cancelSleepTimer() {
        setSleepTimer(.off)
    }

    public func dismissSleepTimerEnded(resume: Bool) {
        sleepTimerEnded = false
        restoreSleepVolumeIfNeeded()
        if resume {
            setPaused(false)
        }
    }

    private func startSleepMonitor() {
        sleepTask?.cancel()
        sleepTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(500))
                guard let self, !self.closed else { break }
                let remaining: Double?
                if self.sleepTimerChoice == .endOfEpisode {
                    remaining = self.duration > 0 ? max(0, (self.duration - self.position) / max(self.effectiveSpeed, 0.25)) : nil
                } else if let deadline = self.sleepDeadline {
                    remaining = max(0, deadline.timeIntervalSinceNow)
                } else {
                    remaining = nil
                }
                guard let rem = remaining, rem.isFinite else { continue }
                self.sleepTimerRemainingSeconds = Self.safeInt(ceil(rem))

                // Smooth audio fade-out over the final 30 seconds.
                if rem <= 30, rem > 0 {
                    if self.sleepOriginalVolume == nil {
                        self.sleepOriginalVolume = self.volume
                    }
                    let baseVol = self.sleepOriginalVolume ?? self.volume
                    self.applyEngineVolume(baseVol * max(0, min(1, rem / 30.0)))
                }

                if rem <= 0.2 {
                    self.triggerSleepTimerExpired()
                    break
                }
            }
        }
    }

    private func triggerSleepTimerExpired() {
        sleepTask?.cancel()
        sleepTask = nil
        sleepDeadline = nil
        sleepTimerChoice = .off
        sleepTimerRemainingSeconds = nil
        sleepTimerEnded = true
        setPaused(true)
        restoreSleepVolumeIfNeeded()
    }

    private func restoreSleepVolumeIfNeeded() {
        if let original = sleepOriginalVolume {
            sleepOriginalVolume = nil
            applyEngineVolume(original)
        }
    }

    // MARK: Telemetry & Redacted Diagnostics

    public func collectStats() -> PlayerStatsSnapshot {
        let sourceLabel: String? = activeRequest.map { req in
            let parts = [req.source.addon, req.source.label].filter { !$0.isEmpty }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        } ?? nil

        if let mpvEngine {
            func str(_ name: String) -> String? {
                guard let s = mpvEngine.stringProperty(name), !s.isEmpty else { return nil }
                return s
            }
            func dbl(_ name: String) -> Double? {
                guard let v = str(name).flatMap(Double.init), v.isFinite else { return nil }
                return v
            }
            func intVal(_ name: String) -> Int? {
                dbl(name).flatMap(Self.safeInt)
            }

            let w = intVal("video-params/w")
            let h = intVal("video-params/h")
            let res = (w != nil && h != nil && (w ?? 0) > 0 && (h ?? 0) > 0) ? "\(w!)×\(h!)" : nil
            let fpsVal = dbl("estimated-vf-fps") ?? dbl("container-fps")
            let fps = fpsVal.map { String(format: "%.2f fps", $0) }
            let primaries = str("video-params/primaries")
            let gamma = str("video-params/gamma")
            let colorSpace: String? = {
                let items = [primaries, gamma].compactMap { $0 }
                return items.isEmpty ? nil : items.joined(separator: " / ")
            }()
            let ch = intVal("audio-params/channel-count")
            let chText: String? = switch ch {
            case 1: "Mono"
            case 2: "Stereo (2.0)"
            case 6: "5.1"
            case 8: "7.1"
            case let n?: "\(n) ch"
            case nil: nil
            }
            return PlayerStatsSnapshot(
                engine: .libmpv,
                container: str("file-format"),
                videoCodec: str("video-codec"),
                resolution: res,
                fps: fps,
                pixelFormat: str("video-params/pixelformat"),
                colorSpace: colorSpace,
                hwdec: str("hwdec-current") ?? (tune.hwdec ? "videotoolbox-copy" : "software"),
                videoBitrateKbps: dbl("video-bitrate").flatMap { Self.safeInt($0 / 1000.0) },
                audioCodec: str("audio-codec-name"),
                audioChannels: chText,
                audioSampleRateHz: intVal("audio-params/samplerate"),
                audioBitrateKbps: dbl("audio-bitrate").flatMap { Self.safeInt($0 / 1000.0) },
                cacheSeconds: dbl("demuxer-cache-duration") ?? max(0, bufferedPosition - position),
                droppedFrames: intVal("frame-drop-count") ?? 0,
                decoderDroppedFrames: intVal("decoder-frame-drop-count") ?? 0,
                avSyncMs: dbl("avsync").map { $0 * 1000.0 },
                speed: effectiveSpeed,
                sourceLabel: sourceLabel
            )
        } else {
            let item = avPlayer?.currentItem
            let size = item?.presentationSize ?? .zero
            let res: String? = {
                guard size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0,
                      let w = Self.safeInt(Double(size.width)),
                      let h = Self.safeInt(Double(size.height))
                else { return nil }
                return "\(w)×\(h)"
            }()
            let event = item?.accessLog()?.events.last
            let kbps = event.flatMap {
                $0.indicatedBitrate.isFinite && $0.indicatedBitrate > 0
                    ? Self.safeInt($0.indicatedBitrate / 1000.0)
                    : nil
            }
            return PlayerStatsSnapshot(
                engine: .avPlayer,
                container: "AVFoundation",
                videoCodec: "Hardware",
                resolution: res,
                fps: nil,
                pixelFormat: nil,
                colorSpace: nil,
                hwdec: "AVFoundation",
                videoBitrateKbps: kbps,
                audioCodec: nil,
                audioChannels: nil,
                audioSampleRateHz: nil,
                audioBitrateKbps: nil,
                cacheSeconds: max(0, bufferedPosition - position),
                droppedFrames: event?.numberOfDroppedVideoFrames ?? 0,
                decoderDroppedFrames: 0,
                avSyncMs: nil,
                speed: effectiveSpeed,
                sourceLabel: sourceLabel
            )
        }
    }

    /// Redacted playback diagnostic summary safe for clipboard sharing (zero URLs, tokens, or paths).
    public func redactedErrorReport() -> String {
        let addon = activeRequest?.source.addon ?? "unknown"
        let label = activeRequest?.source.label ?? "unknown"
        let kind = activeRequest?.card.kind ?? "unknown"
        let err = errorMessage ?? "none"
        #if os(tvOS)
        let header = "Polarity tvOS Playback Report"
        #else
        let header = "Polarity iOS Playback Report"
        #endif
        let lines = [
            header,
            "Engine: \(engineKind.rawValue)",
            "Kind: \(kind)",
            "Source: \(addon) (\(label))",
            "Hardware Decode: \(tune.hwdec ? "on" : "off")",
            "Position: \(PlaybackTimeFormat.clock(position)) / \(PlaybackTimeFormat.clock(duration))",
            "Stage: \(startupStage.isEmpty ? "playing" : startupStage)",
            "Error: \(err)",
        ]
        return lines.joined(separator: "\n")
    }

    public func saveProgressNow() {
        guard let client,
              let req = activeRequest,
              !req.card.id.hasPrefix("local:"),
              !req.videoId.hasPrefix("local:"),
              duration.isFinite,
              position.isFinite,
              duration > 30,
              position > 5
        else { return }
        let entry = Resume(
            metaId: req.card.id,
            videoId: req.videoId,
            kind: req.card.kind,
            name: req.card.name,
            poster: req.card.poster,
            background: req.card.background,
            season: req.season,
            episode: req.episode,
            episodeTitle: req.episodeTitle,
            position: position,
            duration: duration,
            streamJson: req.source.streamJson,
            updatedAt: 0
        )
        try? client.saveProgress(resume: entry)
    }

    public func close() {
        guard !closed else { return }
        loadGeneration &+= 1
        activeEngineGeneration = 0
        closed = true
        saveProgressNow()
        loadTask?.cancel()
        hydrationTask?.cancel()
        startupWatchdogTask?.cancel()
        saveTask?.cancel()
        upNextTask?.cancel()
        previewTask?.cancel()
        avTrackLoadTask?.cancel()
        autoSkipNoticeTask?.cancel()
        sleepTask?.cancel()
        loadTask = nil
        hydrationTask = nil
        hydrationStartedForVideoId = nil
        startupWatchdogTask = nil
        saveTask = nil
        upNextTask = nil
        previewTask = nil
        avTrackLoadTask = nil
        autoSkipNoticeTask = nil
        sleepTask = nil
        restoreSleepVolumeIfNeeded()

        if let mpvEngine {
            mpvEngine.close()
            self.mpvEngine = nil
        }
        teardownAVPlayer()
        mediaSession.deactivate()
        mediaSession.clearHandlers()
        onRequestNextEpisode = nil
    }

    // MARK: Engine Setup & Events

    private func configureAVPictureInPicture() {
        guard AVPictureInPictureController.isPictureInPictureSupported() else {
            isPiPSupported = false
            return
        }
        if let pip = AVPictureInPictureController(playerLayer: avSurface.playerLayer) {
            pip.delegate = pipProxy
            #if os(iOS)
            pip.canStartPictureInPictureAutomaticallyFromInline = true
            #endif
            pipController = pip
            isPiPSupported = true
            syncAVTeardownState()
        } else {
            isPiPSupported = false
        }
    }

    private func openStream(url: String, headers: [Header], startSeconds: Double, generation: UInt64) {
        guard !closed, loadGeneration == generation else { return }
        activeEngineGeneration = generation
        if let mpvEngine {
            let fields = headerFields(headers: headers)
            mpvEngine.loadURL(url, headers: fields, startSeconds: startSeconds)
            applyTune(tune)
            applySubtitleAppearance(subtitleAppearance)
        } else {
            openAVPlayer(url: url, headers: headers, startSeconds: startSeconds, generation: generation)
        }
    }

    private func openAVPlayer(url: String, headers: [Header], startSeconds: Double, generation: UInt64) {
        teardownAVPlayer()
        guard let parsed = URL(string: url) else {
            handleEngineFailure("Invalid stream URL")
            return
        }
        var headerMap: [String: String] = [:]
        for h in headers {
            headerMap[h.name] = h.value
        }
        let asset = AVURLAsset(
            url: parsed,
            options: headerMap.isEmpty ? nil : ["AVURLAssetHTTPHeaderFieldsKey": headerMap]
        )
        let item = AVPlayerItem(asset: asset)
        let player = AVPlayer(playerItem: item)
        avPlayer = player
        avSurface.playerLayer.player = player
        applyTune(tune)
        applyEngineVolume(volume)

        if pipController == nil {
            configureAVPictureInPicture()
        }

        if startSeconds > 0.5 {
            player.seek(to: CMTime(seconds: startSeconds, preferredTimescale: 600))
        }
        player.play()
        player.rate = Float(effectiveSpeed)
        paused = false

        avStatusObservation = Self.observeItemStatus(item) { [weak self] status, errText in
            Task { @MainActor in
                guard let self,
                      !self.closed,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation
                else { return }
                if status == .failed {
                    self.handleEngineFailure(errText ?? "AVPlayer failed to open stream")
                } else if status == .readyToPlay, let currentItem = self.avPlayer?.currentItem {
                    self.scheduleAVTrackLoad(for: currentItem, generation: generation)
                }
            }
        }

        let interval = CMTime(seconds: 0.5, preferredTimescale: 600)
        avTimeObserver = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { [weak self] time in
            Task { @MainActor in
                guard let self,
                      !self.closed,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation,
                      let currentItem = self.avPlayer?.currentItem
                else { return }
                if currentItem.status == .failed {
                    self.handleEngineFailure(currentItem.error?.localizedDescription ?? "AVPlayer failed to open stream")
                    return
                }
                let secs = time.seconds
                if secs.isFinite {
                    self.handlePosition(secs)
                }
                let dur = currentItem.duration.seconds
                if dur.isFinite, dur > 0 {
                    self.handleDuration(dur)
                    if !self.loaded {
                        self.handleLoaded()
                    }
                }
                if let range = currentItem.loadedTimeRanges.map(\.timeRangeValue).max(by: {
                    CMTimeGetSeconds(CMTimeAdd($0.start, $0.duration)) < CMTimeGetSeconds(CMTimeAdd($1.start, $1.duration))
                }) {
                    let end = CMTimeGetSeconds(CMTimeAdd(range.start, range.duration))
                    if end.isFinite {
                        self.handleBufferedPosition(end)
                    }
                }
                self.handleBuffering(currentItem.isPlaybackBufferEmpty && !currentItem.isPlaybackLikelyToKeepUp)
            }
        }
        avEndObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemDidPlayToEndTime,
            object: item,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                guard let self,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation
                else { return }
                self.handleEOF()
            }
        }
        avFailObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemFailedToPlayToEndTime,
            object: item,
            queue: .main
        ) { [weak self] note in
            let err = (note.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? NSError)?.localizedDescription
            Task { @MainActor in
                guard let self,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation
                else { return }
                self.handleEngineFailure(err ?? "Playback stopped due to a network or decoding error")
            }
        }
        syncAVTeardownState()
    }

    private func scheduleAVTrackLoad(for item: AVPlayerItem, generation: UInt64) {
        avTrackLoadTask?.cancel()
        avTrackLoadTask = Task { @MainActor [weak self] in
            guard let self,
                  !self.closed,
                  self.activeEngineGeneration == generation,
                  self.loadGeneration == generation
            else { return }
            await self.refreshAVPlayerTracks(for: item)
            guard !Task.isCancelled,
                  !self.closed,
                  self.activeEngineGeneration == generation,
                  self.loadGeneration == generation
            else { return }
            self.chooseAVTracksIfNeeded(for: item)
        }
    }

    private func refreshAVPlayerTracks(for item: AVPlayerItem) async {
        let asset = item.asset
        var built: [PlaybackTrack] = []
        var audioMap: [Int: AVMediaSelectionOption] = [:]
        var subMap: [Int: AVMediaSelectionOption] = [:]

        if let audioGroup = try? await asset.loadMediaSelectionGroup(for: .audible) {
            let selected = item.currentMediaSelection.selectedMediaOption(in: audioGroup)
            for (idx, opt) in audioGroup.options.enumerated() {
                let id = idx + 1
                audioMap[id] = opt
                let lang = opt.extendedLanguageTag ?? opt.locale?.language.languageCode?.identifier
                built.append(PlaybackTrack(
                    id: id,
                    kind: "audio",
                    label: opt.displayName,
                    lang: lang,
                    selected: opt == selected
                ))
            }
        }

        if let subGroup = try? await asset.loadMediaSelectionGroup(for: .legible) {
            let selected = item.currentMediaSelection.selectedMediaOption(in: subGroup)
            for (idx, opt) in subGroup.options.enumerated() {
                // Skip forced-only internal options unless explicitly selected.
                if opt.hasMediaCharacteristic(.containsOnlyForcedSubtitles), opt != selected { continue }
                let id = 1001 + idx
                subMap[id] = opt
                let lang = opt.extendedLanguageTag ?? opt.locale?.language.languageCode?.identifier
                built.append(PlaybackTrack(
                    id: id,
                    kind: "sub",
                    label: opt.displayName,
                    lang: lang,
                    selected: opt == selected,
                    isForced: opt.hasMediaCharacteristic(.containsOnlyForcedSubtitles),
                    isHearingImpaired: opt.hasMediaCharacteristic(.describesMusicAndSoundForAccessibility)
                ))
            }
        }

        guard !Task.isCancelled, !closed else { return }
        avAudioOptions = audioMap
        avSubtitleOptions = subMap
        tracks = built
    }

    private func chooseAVTracksIfNeeded(for item: AVPlayerItem) {
        guard !tracksChosen else { return }
        let audio = tracks.filter { $0.kind == "audio" }
        guard !audio.isEmpty || !tracks.isEmpty else { return }
        tracksChosen = true
        let p = preferences

        if !p.audioLanguage.isEmpty,
           let match = audio.first(where: { PlayerPreferences.base($0.lang) == p.audioLanguage }),
           !match.selected {
            selectAudioTrack(match)
        }
        let playingAudio = audio.first { PlayerPreferences.base($0.lang) == p.audioLanguage && !p.audioLanguage.isEmpty }
            ?? audio.first(where: \.selected) ?? audio.first
        let audioLang = PlayerPreferences.base(playingAudio?.lang)

        let subs = tracks.filter { $0.kind == "sub" }
        let wantSubs = !p.subtitleLanguage.isEmpty && !(p.subtitlesForeignOnly && audioLang == p.subtitleLanguage)
        if !wantSubs {
            selectSubtitleTrack(nil)
        } else if let match = subs.first(where: { PlayerPreferences.base($0.lang) == p.subtitleLanguage }) {
            selectSubtitleTrack(match)
        }
    }

    private nonisolated static func seekAVPlayer(
        _ player: AVPlayer,
        to time: CMTime,
        completion: @escaping @Sendable (Bool) -> Void
    ) {
        player.seek(to: time, toleranceBefore: .zero, toleranceAfter: .zero, completionHandler: completion)
    }

    private nonisolated static func seekAVPlayerKeyframe(
        _ player: AVPlayer,
        to time: CMTime,
        completion: @escaping @Sendable (Bool) -> Void
    ) {
        player.seek(to: time, toleranceBefore: .positiveInfinity, toleranceAfter: .positiveInfinity, completionHandler: completion)
    }

    private nonisolated static func observeItemStatus(
        _ item: AVPlayerItem,
        handler: @escaping @Sendable (AVPlayerItem.Status, String?) -> Void
    ) -> NSKeyValueObservation {
        item.observe(\.status, options: [.new]) { observedItem, _ in
            handler(observedItem.status, observedItem.error?.localizedDescription)
        }
    }

    private func teardownAVPlayer() {
        avTrackLoadTask?.cancel()
        avTrackLoadTask = nil
        avStatusObservation?.invalidate()
        avStatusObservation = nil
        if let obs = avTimeObserver, let player = avPlayer {
            player.removeTimeObserver(obs)
        }
        avTimeObserver = nil
        if let endObs = avEndObserver {
            NotificationCenter.default.removeObserver(endObs)
        }
        avEndObserver = nil
        if let failObs = avFailObserver {
            NotificationCenter.default.removeObserver(failObs)
        }
        avFailObserver = nil
        avAudioOptions.removeAll()
        avSubtitleOptions.removeAll()
        avPlayer?.pause()
        avPlayer = nil
        avSurface.playerLayer.player = nil
        pipController?.delegate = nil
        pipController = nil
        isPiPActive = false
        syncAVTeardownState()
    }

    private func wireMediaSession() {
        mediaSession.onPlay = { [weak self] in self?.setPaused(false) }
        mediaSession.onPause = { [weak self] in self?.setPaused(true) }
        mediaSession.onTogglePause = { [weak self] in self?.togglePause() }
        mediaSession.onSkipForward = { [weak self] secs in self?.seek(by: secs) }
        mediaSession.onSkipBackward = { [weak self] secs in self?.seek(by: -secs) }
        mediaSession.onSeekAbsolute = { [weak self] pos in self?.seek(to: pos) }
        mediaSession.onNextTrack = { [weak self] in self?.onRequestNextEpisode?() }
    }

    private func startProgressAutoSave() {
        saveTask?.cancel()
        saveTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(5))
                guard let self, !self.closed else { break }
                if !self.paused {
                    self.saveProgressNow()
                }
            }
        }
    }

    private func updateNowPlaying() {
        guard let req = activeRequest else { return }
        mediaSession.updateNowPlaying(
            title: req.card.name,
            subtitle: req.subtitle,
            position: position,
            duration: duration,
            rate: effectiveSpeed,
            paused: paused,
            artworkURL: req.card.poster ?? req.card.background,
            hasNextTrack: req.nextEpisode != nil
        )
    }

    private func rebuildMergedSkipSegments() {
        let fromChapters = PlaybackChapter.deriveSkipSegments(from: chapters, duration: duration)
        mergedSkipSegments = PlaybackChapter.mergeSkipSegments(online: skipSegments, chapters: fromChapters)
        refreshDynamicOverlays()
    }

    private func fetchSeekPreviewsIfNeeded() {
        guard preferences.seekPreviews,
              let client,
              let req = activeRequest,
              duration.isFinite,
              duration > 30,
              let durationMs = Self.safeUInt64(duration * 1000.0),
              durationMs > 0,
              previewFetchedVideoId != req.videoId,
              !req.source.url.hasPrefix("file://"),
              !req.source.url.hasPrefix("/")
        else { return }
        previewFetchedVideoId = req.videoId
        previewTask?.cancel()
        previewTask = Task { [weak self] in
            guard let track = (try? await client.seekPreviews(videoId: req.videoId, durationMs: durationMs)) ?? nil,
                  !Task.isCancelled,
                  let self,
                  !self.closed,
                  self.activeRequest?.videoId == req.videoId
            else { return }
            self.seekPreviews = track
            var seen = Set<String>()
            let firstSheets = track.cues.map(\.sheet).filter { seen.insert($0).inserted }.prefix(2)
            await ImagePipeline.shared.prefetch(urls: Array(firstSheets), maxPixelSize: 4096)
        }
    }

    private func refreshDynamicOverlays() {
        let segments = mergedSkipSegments ?? skipSegments
        let canOfferUpNext = preferences.autoplayNext
            && activeRequest?.nextEpisode != nil
            && !upNextDismissed
            && sleepTimerChoice != .endOfEpisode
            && !sleepTimerEnded
        let includeCredits = !canOfferUpNext

        activeSkip = SkipSegmentHit.active(at: position, in: segments, includeCredits: includeCredits)
        if let hit = activeSkip,
           (hit.kind == .intro || hit.kind == .recap),
           !autoSkipped.contains(hit.startSeconds) {
            let wanted = hit.kind == .intro ? preferences.autoSkipIntro : preferences.autoSkipRecap
            if wanted {
                autoSkipped.insert(hit.startSeconds)
                seek(to: hit.endSeconds + 0.05)
                showAutoSkipNotice(hit.kind == .intro ? "Intro skipped" : "Recap skipped")
                return
            }
        }
        let hasPostCredits = segments?.postCredits != nil
        let nearOutro = !hasPostCredits && (segments?.outro.map { position >= $0.start } ?? false)
        let nearEnd = duration > 120 && (duration - position) <= 15
        if nearOutro || nearEnd {
            if canOfferUpNext, preferences.nextUpAtCredits, upNextRemaining == nil {
                startUpNextCountdown()
            }
        } else if !ended, upNextTask != nil || upNextRemaining != nil {
            upNextTask?.cancel()
            upNextTask = nil
            upNextRemaining = nil
        }
    }

    private func showAutoSkipNotice(_ text: String) {
        lastAutoSkipNotice = text
        autoSkipNoticeTask?.cancel()
        autoSkipNoticeTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(3))
            guard !Task.isCancelled, let self else { return }
            self.lastAutoSkipNotice = nil
        }
    }

    private func startUpNextCountdown() {
        guard upNextTask == nil,
              preferences.autoplayNext,
              !upNextDismissed,
              sleepTimerChoice != .endOfEpisode,
              !sleepTimerEnded
        else { return }
        let from = max(3, preferences.countdownSeconds)
        upNextRemaining = from
        upNextTask = Task { [weak self] in
            var remaining = from
            while remaining > 0 {
                try? await Task.sleep(for: .seconds(1))
                guard let self, !Task.isCancelled, !self.closed else { return }
                if self.paused { continue }
                remaining -= 1
                self.upNextRemaining = remaining
            }
            if let self, !Task.isCancelled, !self.closed {
                self.upNextTask = nil
            }
        }
    }

    private var isAcceptingEngineEvents: Bool {
        !closed && activeEngineGeneration != 0 && activeEngineGeneration == loadGeneration
    }

    fileprivate func handlePosition(_ value: Double) {
        guard isAcceptingEngineEvents, value.isFinite, value >= 0 else { return }
        if let target = seekTarget, let issued = seekIssuedAt {
            if abs(value - target) > seekLandingTolerance && (ContinuousClock.now - issued) < seekStaleWindow {
                return
            }
            seekTarget = nil
            seekIssuedAt = nil
        }
        position = value
        refreshDynamicOverlays()
    }

    fileprivate func handleDuration(_ value: Double) {
        guard isAcceptingEngineEvents, value.isFinite, value >= 0 else { return }
        if isSuspectedPlaceholderClip(duration: value) {
            if failoverFromCurrentSource(reason: "This source returned a placeholder error clip.") {
                return
            }
        }
        let changed = abs(duration - value) > 0.5
        duration = value
        if value >= 45, let src = activeSource {
            SourceReliabilityTracker.shared.recordSuccess(source: src)
        }
        if changed {
            rebuildMergedSkipSegments()
            fetchSeekPreviewsIfNeeded()
        }
        updateNowPlaying()
    }

    fileprivate func handleBufferedPosition(_ value: Double) {
        guard isAcceptingEngineEvents else { return }
        guard value.isFinite, value >= 0 else { return }
        bufferedPosition = value
    }

    fileprivate func handleSeeking(_ value: Bool) {
        guard isAcceptingEngineEvents else { return }
        isSeeking = value
    }

    fileprivate func handlePaused(_ value: Bool) {
        guard isAcceptingEngineEvents else { return }
        paused = value
        updateNowPlaying()
    }

    fileprivate func handleBuffering(_ value: Bool) {
        guard isAcceptingEngineEvents else { return }
        buffering = value
    }

    fileprivate func handleTrackListJSON(_ json: String) {
        guard isAcceptingEngineEvents else { return }
        tracks = PlaybackTrack.parseMpvTrackList(json: json)
        if let selectedExt = tracks.first(where: { $0.kind == "sub" && $0.selected && $0.isExternal })?.externalFilename {
            selectedExternalSubtitleURL = selectedExt
        }
        chooseTracksIfNeeded()
    }

    fileprivate func handleChapterListJSON(_ json: String) {
        guard isAcceptingEngineEvents else { return }
        chapters = PlaybackChapter.parseMpvChapterList(json: json)
        rebuildMergedSkipSegments()
    }

    fileprivate func handlePiPStateChanged(active: Bool) {
        isPiPActive = active
    }

    // MARK: Settings → Subtitles & Audio

    /// Picks the audio and subtitle tracks by the preferred languages, once per file (a track picked by hand
    /// afterwards stands): audio in `audioLanguage` when the file has it; subtitles in `subtitleLanguage`, or none
    /// when that's off, or (foreign-only) when the audio is already in that language.
    private func chooseTracksIfNeeded() {
        guard !tracksChosen, let mpvEngine else { return }
        let audio = tracks.filter { $0.kind == "audio" }
        guard !audio.isEmpty else { return }
        tracksChosen = true
        let p = preferences

        if !p.audioLanguage.isEmpty,
           let match = audio.first(where: { PlayerPreferences.base($0.lang) == p.audioLanguage }),
           !match.selected {
            mpvEngine.selectAudioTrack(match.id)
        }
        let playingAudio = audio.first { PlayerPreferences.base($0.lang) == p.audioLanguage && !p.audioLanguage.isEmpty }
            ?? audio.first(where: \.selected) ?? audio.first
        let audioLang = PlayerPreferences.base(playingAudio?.lang)
        intendedAudioLanguage = audioLang

        let subs = tracks.filter { $0.kind == "sub" }
        let wantSubs = !p.subtitleLanguage.isEmpty && !(p.subtitlesForeignOnly && audioLang == p.subtitleLanguage)
        if !wantSubs {
            mpvEngine.selectSubtitleTrack(0)
        } else if let match = subs.first(where: { PlayerPreferences.base($0.lang) == p.subtitleLanguage }) {
            mpvEngine.selectSubtitleTrack(match.id)
        } else {
            mpvEngine.selectSubtitleTrack(0)
            chooseExternalSubtitleIfNeeded(audioLang: audioLang)
        }
    }

    /// No embedded subtitle in the wanted language: one from an add-on, when one has it.
    private func chooseExternalSubtitleIfNeeded(audioLang overrideAudioLang: String? = nil) {
        let p = preferences
        guard tracksChosen, !p.subtitleLanguage.isEmpty, let mpvEngine else { return }
        let subs = tracks.filter { $0.kind == "sub" }
        if subs.contains(where: { PlayerPreferences.base($0.lang) == p.subtitleLanguage }) { return }
        let audioLang = overrideAudioLang
            ?? intendedAudioLanguage
            ?? PlayerPreferences.base(tracks.first { $0.kind == "audio" && $0.selected }?.lang)
        if p.subtitlesForeignOnly && audioLang == p.subtitleLanguage { return }
        if let ext = externalSubtitles.first(where: { PlayerPreferences.base($0.lang) == p.subtitleLanguage }) {
            selectedExternalSubtitleURL = ext.url
            mpvEngine.addSubtitleURL(ext.url)
        }
    }

    /// A changed subtitle style, applied at once (Subtitle Style in the player); playback settings and
    /// the delay set for this video stay.
    public func applySubtitleStyle(from next: PlayerPreferences) {
        let delay = subtitleAppearance.delaySeconds
        preferences.subtitleSize = next.subtitleSize
        preferences.subtitleRaise = next.subtitleRaise
        preferences.subtitleColor = next.subtitleColor
        preferences.subtitleOpacity = next.subtitleOpacity
        preferences.subtitleOutline = next.subtitleOutline
        preferences.subtitleOutlineColor = next.subtitleOutlineColor
        preferences.subtitleBackground = next.subtitleBackground
        preferences.subtitleFont = next.subtitleFont
        preferences.subtitleFontFromSubtitles = next.subtitleFontFromSubtitles
        applySubtitlePreferences()
        if abs(delay - subtitleAppearance.delaySeconds) > 0.0001 {
            var kept = subtitleAppearance
            kept.delaySeconds = delay
            applySubtitleAppearance(kept)
        }
    }

    private func applySubtitlePreferences() {
        let p = preferences
        subtitleAppearance = SubtitleAppearance(
            scale: Double(min(max(p.subtitleSize, 60), 180)) / 100,
            delaySeconds: min(max(p.subtitleDelay, -10.0), 10.0),
            verticalPosition: max(60, 95 - min(max(p.subtitleRaise, 0), 40))
        )
        guard let mpvEngine else { return }
        applySubtitleAppearance(subtitleAppearance)

        func color(_ hex: String, alpha: Int) -> String {
            let clean = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#")).uppercased()
            let a = String(format: "%02X", min(max(alpha, 0), 255))
            return "#\(a)\(clean.count == 6 ? clean : "FFFFFF")"
        }
        mpvEngine.setProperty("sub-color", value: color(p.subtitleColor, alpha: Int(Double(p.subtitleOpacity) * 2.55)))
        let outlinePx: [String: String] = ["none": "0", "thin": "1.6", "medium": "2.6", "thick": "3.8"]
        mpvEngine.setProperty("sub-border-size", value: outlinePx[p.subtitleOutline] ?? "1.6")
        mpvEngine.setProperty("sub-border-color", value: color(p.subtitleOutlineColor, alpha: 255))
        mpvEngine.setProperty("sub-shadow-offset", value: p.subtitleOutline == "none" && p.subtitleBackground == 0 ? "0" : "1")
        if p.subtitleBackground > 0 {
            mpvEngine.setProperty("sub-border-style", value: "background-box")
            mpvEngine.setProperty("sub-back-color", value: color("#000000", alpha: Int(Double(p.subtitleBackground) * 2.55)))
        } else {
            mpvEngine.setProperty("sub-border-style", value: "outline-and-shadow")
        }
        mpvEngine.setProperty("sub-font", value: p.subtitleFontFace)
        mpvEngine.setProperty("sub-ass-override", value: p.subtitleFontFromSubtitles ? "scale" : "force")
    }

    fileprivate func handleLoaded() {
        guard isAcceptingEngineEvents else { return }
        startupWatchdogTask?.cancel()
        startupWatchdogTask = nil
        if duration > 0, isSuspectedPlaceholderClip(duration: duration) {
            if failoverFromCurrentSource(reason: "This source returned a placeholder error clip.") {
                return
            }
        }
        loaded = true
        buffering = false
        startupStage = ""
        failoverStatus = nil
        if let src = activeSource, (duration <= 0 || duration >= 45) {
            SourceReliabilityTracker.shared.recordSuccess(source: src)
        }
        updateNowPlaying()
    }

    fileprivate func handleEOF() {
        guard isAcceptingEngineEvents else { return }
        if isSuspectedPlaceholderClip(duration: duration) {
            if failoverFromCurrentSource(reason: "This source returned a placeholder error clip.") {
                return
            }
        }
        ended = true
        buffering = false
        saveProgressNow()
        if sleepTimerChoice == .endOfEpisode {
            triggerSleepTimerExpired()
            return
        }
        if activeRequest?.nextEpisode != nil, preferences.autoplayNext, !upNextDismissed {
            startUpNextCountdown()
        }
    }

    fileprivate func handleEngineFailure(_ message: String) {
        guard isAcceptingEngineEvents else { return }
        handleFailure(message)
    }

    fileprivate func handleFailure(_ message: String) {
        guard !closed else { return }
        startupWatchdogTask?.cancel()
        startupWatchdogTask = nil
        if !loaded, failoverFromCurrentSource(reason: message) {
            return
        }
        if let bad = activeSource {
            SourceReliabilityTracker.shared.recordFailure(source: bad)
        }
        // Terminal failure: stop any playing engine cleanly so stale media never keeps playing behind errors.
        activeEngineGeneration = 0
        mpvEngine?.stop()
        teardownAVPlayer()
        failoverStatus = nil
        errorMessage = message
        buffering = false
    }
}
