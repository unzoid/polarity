import AVFoundation
import AVKit
import CoreMedia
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

#if os(iOS)
/// Thread-safe token wrapping a UIKit background task for flushing SQLite progress saves on dismiss/background.
private final class ProgressFlushBackgroundTask: @unchecked Sendable {
    private let lock = NSLock()
    private var id: UIBackgroundTaskIdentifier = .invalid

    @MainActor
    func begin() {
        let taskId = UIApplication.shared.beginBackgroundTask(withName: "PolarProgressFlush") {
            self.end()
        }
        lock.lock()
        id = taskId
        lock.unlock()
    }

    func end() {
        lock.lock()
        let taskId = id
        id = .invalid
        lock.unlock()
        guard taskId != .invalid else { return }
        Task { @MainActor in
            UIApplication.shared.endBackgroundTask(taskId)
        }
    }
}
#endif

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
        // synchronous `loadURL` / `stop` generation changes. Ignore callbacks while handed off to AVPlayer.
        if Thread.isMainThread {
            MainActor.assumeIsolated {
                guard target.engineKind == .libmpv else { return }
                block(target)
            }
        } else {
            Task { @MainActor in
                guard target.engineKind == .libmpv else { return }
                block(target)
            }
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

    func mpvEngine(_ engine: PolarMpvEngine, didUpdateSubtitleDelay delaySeconds: Double) {
        withOwner { $0.handleSubtitleDelay(delaySeconds) }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didFailToAddSubtitleURL url: String, message: String) {
        withOwner { $0.handleAddSubtitleFailure(url: url, message: message) }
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
        withOwner { $0.handlePiPStartFailed() }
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
    let stallObserver: NSObjectProtocol?
    let statusObservation: NSKeyValueObservation?
    let timeControlStatusObservation: NSKeyValueObservation?
    let rateObservation: NSKeyValueObservation?
    let externalPlaybackObservation: NSKeyValueObservation?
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
    private var avStallObserver: NSObjectProtocol?
    private var avStatusObservation: NSKeyValueObservation?
    private var avTimeControlStatusObservation: NSKeyValueObservation?
    private var avRateObservation: NSKeyValueObservation?
    private var avExternalPlaybackObservation: NSKeyValueObservation?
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
        stallObserver: NSObjectProtocol?,
        statusObservation: NSKeyValueObservation?,
        timeControlStatusObservation: NSKeyValueObservation?,
        rateObservation: NSKeyValueObservation?,
        externalPlaybackObservation: NSKeyValueObservation?,
        pipController: AVPictureInPictureController?
    ) {
        lock.lock()
        self.avPlayer = player
        self.avTimeObserver = timeObserver
        self.avEndObserver = endObserver
        self.avFailObserver = failObserver
        self.avStallObserver = stallObserver
        self.avStatusObservation = statusObservation
        self.avTimeControlStatusObservation = timeControlStatusObservation
        self.avRateObservation = rateObservation
        self.avExternalPlaybackObservation = externalPlaybackObservation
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
            stallObserver: avStallObserver,
            statusObservation: avStatusObservation,
            timeControlStatusObservation: avTimeControlStatusObservation,
            rateObservation: avRateObservation,
            externalPlaybackObservation: avExternalPlaybackObservation,
            pipController: pipController
        )
        avPlayer = nil
        avTimeObserver = nil
        avEndObserver = nil
        avFailObserver = nil
        avStallObserver = nil
        avStatusObservation = nil
        avTimeControlStatusObservation = nil
        avRateObservation = nil
        avExternalPlaybackObservation = nil
        pipController = nil
        lock.unlock()

        for task in running {
            task.cancel()
        }
        box.statusObservation?.invalidate()
        box.timeControlStatusObservation?.invalidate()
        box.rateObservation?.invalidate()
        box.externalPlaybackObservation?.invalidate()
        if let end = box.endObserver {
            NotificationCenter.default.removeObserver(end)
        }
        if let fail = box.failObserver {
            NotificationCenter.default.removeObserver(fail)
        }
        if let stall = box.stallObserver {
            NotificationCenter.default.removeObserver(stall)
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

/// Isolated high-frequency playback clock state read only by timeline and timecode leaf views
/// so continuous playhead and buffer ticks never invalidate the full player view hierarchy.
@Observable
@MainActor
public final class PlayerClockState {
    public internal(set) var position: Double = 0
    public internal(set) var duration: Double = 0
    public internal(set) var bufferedPosition: Double = 0

    public init() {}
}

/// Unified `@Observable` player controller driving `PolarMpvEngine` (LGPL `libmpv` loaded via `dlopen`)
/// with automatic `AVPlayer` fallback, Rust stream probing, skip segments, seek preview sprites,
/// subtitle add-ons, `crates/player::Tune` presets, Apple media session & PiP controls,
/// sleep timer, stats telemetry, and 5-second progress auto-save.
@Observable
@MainActor
public final class PolarPlayerController {
    public private(set) var engineKind: PlaybackEngineKind = .avPlayer
    /// High-frequency playhead, duration, and buffer state isolated from root player views.
    public let clock = PlayerClockState()
    /// Backwards-compatible playhead accessor forwarding to `clock.position`.
    public var position: Double { clock.position }
    /// Backwards-compatible duration accessor forwarding to `clock.duration`.
    public var duration: Double { clock.duration }
    /// Backwards-compatible buffer accessor forwarding to `clock.bufferedPosition`.
    public var bufferedPosition: Double { clock.bufferedPosition }
    /// Discrete threshold flag flipped only when entering or leaving the post-credits window so
    /// root player views never observe continuous `clock.position` ticks.
    public private(set) var inPostCreditsWindow: Bool = false
    /// Discrete readiness flag flipped once when the active stream's duration becomes known (`> 0`).
    public private(set) var hasKnownDuration: Bool = false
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
    public private(set) var isLoadingExternalSubtitles: Bool = false
    public private(set) var selectedExternalSubtitleURL: String?
    public private(set) var skipSegments: SkipSegments?
    public private(set) var mergedSkipSegments: SkipSegments?
    public private(set) var activeSkip: SkipSegmentHit?
    public private(set) var lastAutoSkipNotice: String?
    public private(set) var seekPreviews: SeekPreviewTrack?
    public private(set) var upNextRemaining: Int?

    public private(set) var isPiPSupported: Bool = false
    public private(set) var isPiPActive: Bool = false
    /// `true` while `AVPlayer` is actively routing video to an external AirPlay display.
    public private(set) var isExternalPlaybackActive: Bool = false
    /// `true` while a `libmpv` session has temporarily handed playback off to `AVPlayer` for AirPlay Video or PiP.
    public private(set) var isUsingAVHandoff: Bool = false
    /// Brief informational banner when an AirPlay/PiP handoff falls back or returns to `libmpv`.
    public private(set) var handoffStatusMessage: String?
    /// `true` when playback has been stalled continuously mid-stream long enough to offer source failover/retry.
    public private(set) var isStalled: Bool = false
    /// `true` while additional backup candidates remain in the failover queue.
    public var hasFallbackCandidates: Bool { !remainingCandidates.isEmpty }
    /// `true` when the active stream has a URL eligible for AirPlay Video / PiP `AVPlayer` handoff.
    public var canHandoffToAVPlayer: Bool {
        guard !closed else { return false }
        guard let rawURL = resolvedStreamURL ?? activeSource?.url,
              let url = Self.resolvePlayableURL(rawURL),
              let scheme = url.scheme?.lowercased()
        else { return false }
        return scheme == "http" || scheme == "https" || scheme == "file"
    }

    public private(set) var sleepTimerChoice: SleepTimerChoice = .off
    public private(set) var sleepTimerRemainingSeconds: Int?
    public private(set) var sleepTimerEnded: Bool = false

    public var speed: Double = 1.0
    /// Software gain percentage (`0...150` on `libmpv`, `0...100` effective on `AVPlayer`).
    /// On iOS, vertical swipe volume gestures should drive `setSystemVolume(_:)` (see `prefersHardwareVolumeSwipe`)
    /// so software gain is reserved for explicit boost above hardware volume.
    public var volume: Double = 100.0
    public var subtitleAppearance = SubtitleAppearance()
    public var tune = PlayerTuneState.loadSaved()
    /// What Settings asks of playback (set before `start`).
    public var preferences = PlayerPreferences()
    /// Suppresses autonomous intro/recap auto-skip (e.g. while inside a Watch Party room).
    public var suppressAutoSkip: Bool = false
    /// Called when Lock Screen / Control Center requests the next episode.
    public var onRequestNextEpisode: (() -> Void)?
    /// Called when Lock Screen / Control Center requests the previous episode.
    public var onRequestPreviousEpisode: (() -> Void)?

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

    private struct HandoffTrackSnapshot {
        let audioTrackID: Int?
        let subtitleTrackID: Int?
        let externalSubtitleURL: String?
    }
    /// Position & track selection snapshotted right before handing off `libmpv` -> `AVPlayer` so
    /// failed or cancelled AirPlay/PiP handoffs never reset playback to `0:00` or lose tracks/external subs.
    private var handoffResumePosition: Double?
    private var handoffTrackSnapshot: HandoffTrackSnapshot?
    private var pendingRollbackTracks: HandoffTrackSnapshot?

    public private(set) var activeRequest: PlaybackSessionRequest?
    public private(set) var videoSurfaceView: UIView

    private var mpvEngine: PolarMpvEngine?
    /// Active `PolarMpvEngine` only when `libmpv` is driving playback (returns `nil` during `AVPlayer` handoff).
    private var activeMpvEngine: PolarMpvEngine? {
        engineKind == .libmpv ? mpvEngine : nil
    }
    private let mpvProxy = MpvDelegateProxy()
    private var avPlayer: AVPlayer?
    private var avTimeObserver: Any?
    private var avEndObserver: NSObjectProtocol?
    private var avFailObserver: NSObjectProtocol?
    private var avStallObserver: NSObjectProtocol?
    private var avStatusObservation: NSKeyValueObservation?
    private var avTimeControlStatusObservation: NSKeyValueObservation?
    private var avRateObservation: NSKeyValueObservation?
    private var avExternalPlaybackObservation: NSKeyValueObservation?
    private var avAudioOptions: [Int: AVMediaSelectionOption] = [:]
    private var avSubtitleOptions: [Int: AVMediaSelectionOption] = [:]
    private var avPreviewSeekInFlight = false
    private let avSurface = AVFallbackSurfaceView(frame: .zero)
    private var pipController: AVPictureInPictureController?
    private let pipProxy = PiPDelegateProxy()

    private struct AVTrackMetadata: Sendable {
        let container: String?
        let videoCodec: String?
        let resolution: String?
        let fps: String?
        let audioCodec: String?
        let audioChannels: String?
        let audioSampleRateHz: Int?
        let audioBitrateKbps: Int?
    }
    private var avTrackMetadata: AVTrackMetadata?
    private var avTrackMetadataItemId: ObjectIdentifier?
    private var cachedMpvStats: PlayerStatsSnapshot?
    private var mpvStatsInFlight = false
    private var resolvedStreamURL: String?
    private var pendingStartPiPOnAVReady = false
    private var appliedAudioChannels: UInt8 = 0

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
    private var stallWatchdogTask: Task<Void, Never>? {
        didSet { teardownState.setTask("stall", stallWatchdogTask) }
    }
    private var previewTask: Task<Void, Never>? {
        didSet { teardownState.setTask("preview", previewTask) }
    }
    private var previewFetchedVideoId: String?
    private var avTrackLoadTask: Task<Void, Never>? {
        didSet { teardownState.setTask("avTracks", avTrackLoadTask) }
    }
    private var avMetadataLoadTask: Task<Void, Never>? {
        didSet { teardownState.setTask("avMetadata", avMetadataLoadTask) }
    }
    private var pipStartTask: Task<Void, Never>? {
        didSet { teardownState.setTask("pipStart", pipStartTask) }
    }
    private var avHandoffWatchdogTask: Task<Void, Never>? {
        didSet { teardownState.setTask("avHandoffWatchdog", avHandoffWatchdogTask) }
    }
    private var handoffNoticeTask: Task<Void, Never>? {
        didSet { teardownState.setTask("handoffNotice", handoffNoticeTask) }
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
    private static let progressSaveQueue = DispatchQueue(
        label: "app.getpolar.player.progress-save",
        qos: .utility
    )
    private var lastAutoSavedVideoId: String?
    private var lastAutoSavedPosition: Double = -1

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
        } else {
            // `libmpv` sessions support PiP by handing off cleanly to `AVPlayer` when requested.
            isPiPSupported = AVPictureInPictureController.isPictureInPictureSupported()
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
            stallObserver: avStallObserver,
            statusObservation: avStatusObservation,
            timeControlStatusObservation: avTimeControlStatusObservation,
            rateObservation: avRateObservation,
            externalPlaybackObservation: avExternalPlaybackObservation,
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
        handoffResumePosition = nil
        handoffTrackSnapshot = nil
        pendingRollbackTracks = nil
        avHandoffWatchdogTask?.cancel()
        avHandoffWatchdogTask = nil
        restoreSleepVolumeIfNeeded()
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
        self.handoffStatusMessage = nil
        self.handoffNoticeTask?.cancel()
        self.handoffNoticeTask = nil
        self.pipStartTask?.cancel()
        self.pipStartTask = nil
        self.pendingStartPiPOnAVReady = false
        self.isUsingAVHandoff = false
        self.isExternalPlaybackActive = false
        self.isStalled = false
        self.stallWatchdogTask?.cancel()
        self.stallWatchdogTask = nil
        self.resolvedStreamURL = nil
        self.cachedMpvStats = nil
        self.mpvStatsInFlight = false
        self.avTrackMetadata = nil
        self.avTrackMetadataItemId = nil
        self.appliedAudioChannels = 0
        if let mpvEngine {
            self.engineKind = .libmpv
            self.videoSurfaceView = mpvEngine.surfaceView
            self.isPiPSupported = AVPictureInPictureController.isPictureInPictureSupported()
        }
        self.ended = false
        self.loaded = false
        self.paused = false
        self.buffering = true
        self.isSeeking = false
        self.clock.position = startAt
        self.clock.duration = 0
        self.clock.bufferedPosition = 0
        self.inPostCreditsWindow = false
        self.hasKnownDuration = false
        self.lastAutoSavedVideoId = nil
        self.lastAutoSavedPosition = -1
        self.tracks = []
        self.chapters = []
        self.externalSubtitles = []
        self.isLoadingExternalSubtitles = false
        self.selectedExternalSubtitleURL = nil
        self.skipSegments = nil
        self.mergedSkipSegments = nil
        self.activeSkip = nil
        self.seekPreviews = nil
        self.upNextRemaining = nil
        self.startupStage = PolarL10n.string("apple_player.stagePreparing", defaultValue: "Preparing")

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
        stallWatchdogTask?.cancel()
        stallWatchdogTask = nil
        pipStartTask?.cancel()
        pipStartTask = nil
        avHandoffWatchdogTask?.cancel()
        avHandoffWatchdogTask = nil
        handoffResumePosition = nil
        handoffTrackSnapshot = nil
        pendingRollbackTracks = nil
        pendingStartPiPOnAVReady = false
        isUsingAVHandoff = false
        isExternalPlaybackActive = false
        isStalled = false
        resolvedStreamURL = nil
        cachedMpvStats = nil
        mpvStatsInFlight = false
        appliedAudioChannels = 0
        if let mpvEngine {
            engineKind = .libmpv
            videoSurfaceView = mpvEngine.surfaceView
        }

        attemptedCount += 1
        let currentReq = baseRequest.withSource(source, resumeAt: startAt)
        self.activeRequest = currentReq
        self.activeSource = source
        self.errorMessage = nil
        self.ended = false
        self.loaded = false
        self.paused = false
        self.buffering = true
        self.clock.position = startAt
        self.clock.duration = 0
        self.clock.bufferedPosition = 0
        self.inPostCreditsWindow = false
        self.hasKnownDuration = false
        self.lastAutoSavedVideoId = nil
        self.lastAutoSavedPosition = -1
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
                    self.startupStage = PolarL10n.string("apple_player.stageProbing", defaultValue: "Probing")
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

            self.resolvedStreamURL = finalURL
            self.startupStage = PolarL10n.string("apple_player.stageConnecting", defaultValue: "Connecting")
            self.armStartupWatchdog(generation: gen, isLocalFile: isLocalFile)
            self.openStream(url: finalURL, headers: source.headers, startSeconds: startAt, generation: gen)
            self.applySubtitlePreferences()
            self.applyPlaybackRate(self.effectiveSpeed)

            // Hydrate skip segments & external subtitles once per video in a dedicated task
            // that survives candidate failover.
            self.hydrateMetadataIfNeeded(for: currentReq, isLocalFile: isLocalFile, client: clientRef)
        }
    }

    private func hydrateMetadataIfNeeded(for request: PlaybackSessionRequest, isLocalFile: Bool, client: PolarClient?) {
        guard !isLocalFile, let client, hydrationStartedForVideoId != request.videoId else { return }
        hydrationStartedForVideoId = request.videoId
        hydrationTask?.cancel()
        isLoadingExternalSubtitles = true
        let videoId = request.videoId
        let kind = request.card.kind
        hydrationTask = Task { [weak self] in
            async let segsTask = try? client.skipSegments(videoId: videoId)
            async let subsTask = client.subtitles(kind: kind, videoId: videoId)
            let (segs, subs) = await (segsTask, subsTask)
            guard let self, !Task.isCancelled, !self.closed, self.activeRequest?.videoId == videoId else { return }
            self.isLoadingExternalSubtitles = false
            self.skipSegments = segs
            self.rebuildMergedSkipSegments()
            self.externalSubtitles = subs
            self.chooseExternalSubtitleIfNeeded()
        }
    }

    private func armStartupWatchdog(generation: UInt64, isLocalFile: Bool) {
        startupWatchdogTask?.cancel()
        guard !isLocalFile else { return }
        let timeoutSeconds = remainingCandidates.isEmpty ? 20 : 15
        startupWatchdogTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(timeoutSeconds))
            guard let self, !Task.isCancelled, !self.closed, self.loadGeneration == generation, !self.loaded else { return }
            let timeoutMsg = PolarL10n.string("apple_player.sourceTimedOut", defaultValue: "This source took too long to start.")
            if !self.failoverFromCurrentSource(reason: timeoutMsg) {
                self.handleFailure(timeoutMsg)
            }
        }
    }

    /// Manually advances to the next remaining failover candidate from the current playback position
    /// (e.g. when a stream stalls mid-playback). Returns `true` if a backup source started.
    @discardableResult
    public func switchToNextCandidate() -> Bool {
        guard !closed, !remainingCandidates.isEmpty, let baseReq = activeRequest else { return false }
        if let bad = activeSource {
            SourceReliabilityTracker.shared.recordFailure(source: bad)
            let addon = bad.addon.trimmingCharacters(in: .whitespacesAndNewlines)
            if !addon.isEmpty {
                failedAddonsInSession.insert(addon)
            }
        }
        let resumePosition = max(0, position)
        requestedStartSeconds = resumePosition
        activeEngineGeneration = 0
        mpvEngine?.stop()
        teardownAVPlayer()
        let nextIdx = SourceAutoPickPlanner.nextCrossAddonIndex(
            in: remainingCandidates,
            failedAddons: failedAddonsInSession
        )
        let nextSource = remainingCandidates.remove(at: nextIdx)
        failoverStatus = PolarL10n.string("apple_player.tryingNextSource", defaultValue: "Trying next source…")
        beginCandidateAttempt(source: nextSource, baseRequest: baseReq, startAt: resumePosition)
        return true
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
        self.failoverStatus = PolarL10n.string("apple_player.tryingNextSource", defaultValue: "Trying next source…")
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
        return PolarL10n.string("apple_player.sourceNotReady", defaultValue: "This source isn't ready right now.")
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
            isAnime: current.isAnime,
            runtimeSec: current.runtimeSec,
            fillerEpisodeIDs: current.fillerEpisodeIDs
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
            isAnime: current.isAnime,
            runtimeSec: current.runtimeSec,
            fillerEpisodeIDs: current.fillerEpisodeIDs
        )
        start(request: retryReq, client: client, fresh: false)
    }

    // MARK: Controls

    public func togglePause() {
        if let mpvEngine = activeMpvEngine {
            let nextPaused = !paused
            paused = nextPaused
            mpvEngine.togglePause()
            updateNowPlaying()
            if nextPaused {
                saveProgressNow()
            }
        } else {
            setPaused(!paused)
        }
    }

    public func setPaused(_ shouldPause: Bool) {
        if let mpvEngine = activeMpvEngine {
            paused = shouldPause
            mpvEngine.setPaused(shouldPause)
            updateNowPlaying()
        } else {
            if let avPlayer {
                if shouldPause {
                    avPlayer.pause()
                } else {
                    avPlayer.defaultRate = Float(effectiveSpeed)
                    avPlayer.play()
                    avPlayer.rate = Float(effectiveSpeed)
                }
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
        clock.position = clamped
        if let mpvEngine = activeMpvEngine {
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
        if let mpvEngine = activeMpvEngine {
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
        if let mpvEngine = activeMpvEngine {
            mpvEngine.setSpeed(rate)
        } else if let avPlayer {
            let target = Float(rate)
            avPlayer.defaultRate = target
            if !paused {
                avPlayer.rate = target
            }
        }
    }

    /// On iOS, vertical right-edge volume swipes should adjust hardware output volume (`setSystemVolume(_:)`)
    /// rather than attenuating software gain (`setVolume(_:)`), reserving software gain for boost above 100%.
    public var prefersHardwareVolumeSwipe: Bool {
        #if os(iOS)
        true
        #else
        false
        #endif
    }

    /// Maximum software gain supported by the active playback engine (`150` on `libmpv`, `100` on `AVPlayer`).
    public var maxSoftwareVolume: Double {
        engineKind == .libmpv ? 150.0 : 100.0
    }

    /// Current iOS hardware output volume (`0.0...1.0`) via `AVAudioSession`.
    public var systemVolume: Double {
        PlayerSceneUtilities.systemVolume
    }

    /// Adjusts iOS hardware output volume (`0.0...1.0`) via `PlayerSceneUtilities`.
    public func setSystemVolume(_ fraction: Double) {
        PlayerSceneUtilities.setSystemVolume(fraction)
    }

    /// Sets software audio gain (`0...150%`, clamped). Values above `100` apply boost on `libmpv`;
    /// `AVPlayer` clamps engine output at `1.0` (`100%`).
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
        if let mpvEngine = activeMpvEngine {
            mpvEngine.setVolume(level)
        } else if let avPlayer {
            avPlayer.volume = Float(min(max(level / 100.0, 0.0), 1.0))
        }
    }

    public func selectAudioTrack(_ track: PlaybackTrack?) {
        intendedAudioLanguage = PlayerPreferences.base(track?.lang)
        if let mpvEngine = activeMpvEngine {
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
        if let mpvEngine = activeMpvEngine {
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
        guard let mpvEngine = activeMpvEngine else { return }
        if let existing = tracks.first(where: { $0.kind == "sub" && $0.externalFilename == sub.url }) {
            mpvEngine.selectSubtitleTrack(existing.id)
        } else {
            mpvEngine.addSubtitleURL(sub.url)
        }
    }

    public func applySubtitleAppearance(_ appearance: SubtitleAppearance) {
        subtitleAppearance = appearance
        if let mpvEngine = activeMpvEngine {
            mpvEngine.setProperty("sub-scale", value: String(format: "%.2f", appearance.scale))
            mpvEngine.setProperty("sub-delay", value: String(format: "%.2f", appearance.delaySeconds))
            mpvEngine.setProperty("sub-pos", value: "\(appearance.verticalPosition)")
        } else if let item = avPlayer?.currentItem {
            applyAVSubtitleStyleRules(to: item)
        }
    }

    /// Shifts subtitle timing by `delta` dialogue lines (`-1` previous line, `+1` next line) via mpv `sub-step`.
    public func stepSubtitleLine(by delta: Int) {
        guard delta != 0, let mpvEngine = activeMpvEngine else { return }
        mpvEngine.stepSubtitleLine(delta)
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
        appliedAudioChannels = activeChannels
        if let mpvEngine = activeMpvEngine {
            for opt in tuneOptions(tune: resolved.asRustTune(audioChannels: activeChannels)) {
                if opt.name == "deband" {
                    mpvEngine.setProperty("deband", value: effectiveMpvDebandValue(for: resolved.deband))
                } else {
                    mpvEngine.setProperty(opt.name, value: opt.value)
                }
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

    private func effectiveMpvDebandValue(for mode: PlayerDebandMode) -> String {
        switch mode {
        case .on: return "yes"
        case .off: return "no"
        case .auto: return (activeRequest?.isAnime == true) ? "yes" : "no"
        }
    }

    private func reapplyAudioTuneFilters(channels: UInt8) {
        appliedAudioChannels = channels
        guard let mpvEngine = activeMpvEngine else { return }
        for opt in tuneOptions(tune: tune.asRustTune(audioChannels: channels)) {
            if opt.name == "deband" {
                mpvEngine.setProperty("deband", value: effectiveMpvDebandValue(for: tune.deband))
            } else {
                mpvEngine.setProperty(opt.name, value: opt.value)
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
        // `PolarMpvSurfaceView` uses an 8-bit `CAEAGLLayer` (`kEAGLColorFormatRGBA8`), which cannot
        // output 10-bit EDR; keep `target-colorspace-hint=no` so HDR streams always tone-map safely.
        engine.setProperty("target-colorspace-hint", value: "no")
        switch mode {
        case .auto:
            engine.setProperty("hdr-compute-peak", value: "no")
            engine.setProperty("tone-mapping", value: "auto")
        case .hdr:
            engine.setProperty("hdr-compute-peak", value: "auto")
            engine.setProperty("tone-mapping", value: "bt.2446a")
        case .sdr:
            engine.setProperty("hdr-compute-peak", value: "auto")
            engine.setProperty("tone-mapping", value: "spline")
        }
    }

    public func togglePictureInPicture() {
        guard isPiPSupported else { return }
        if let pipController, pipController.isPictureInPictureActive {
            pipController.stopPictureInPicture()
            return
        }
        if engineKind == .libmpv {
            if !handoffToAVPlayerForExternalPlaybackOrPiP(startPiP: true) {
                showHandoffNotice(
                    PolarL10n.string("apple_player.pipUnavailableForStream", defaultValue: "Picture in Picture isn't available for this stream.")
                )
            }
            return
        }
        guard let pipController else { return }
        if pipController.isPictureInPicturePossible {
            pipController.startPictureInPicture()
        } else {
            pendingStartPiPOnAVReady = true
            attemptPendingPiPStart(generation: activeEngineGeneration)
        }
    }

    /// Hands playback from `libmpv` to `AVPlayer` at the current position so AirPlay Video and
    /// Picture in Picture work natively. Returns `false` if the active stream URL cannot be handed off.
    /// If `AVPlayer` fails to decode the container/codec, playback automatically rolls back to `libmpv`.
    @discardableResult
    public func handoffToAVPlayerForExternalPlaybackOrPiP(startPiP: Bool = false) -> Bool {
        guard !closed else { return false }
        if engineKind == .avPlayer {
            if startPiP {
                guard let pipController, isPiPSupported else { return false }
                if pipController.isPictureInPicturePossible {
                    pipController.startPictureInPicture()
                } else {
                    pendingStartPiPOnAVReady = true
                    attemptPendingPiPStart(generation: activeEngineGeneration)
                }
            }
            return true
        }
        guard canHandoffToAVPlayer,
              let rawURL = resolvedStreamURL ?? activeSource?.url,
              let source = activeSource
        else { return false }

        let resumeAt = max(0, position)
        let wasPaused = paused
        let selectedAudioID = tracks.first(where: { $0.kind == "audio" && $0.selected })?.id
        let selectedSub = tracks.first(where: { $0.kind == "sub" && $0.selected })
        let selectedExtURL = selectedExternalSubtitleURL ?? (selectedSub?.isExternal == true ? selectedSub?.externalFilename : nil)
        handoffResumePosition = resumeAt
        handoffTrackSnapshot = HandoffTrackSnapshot(
            audioTrackID: selectedAudioID,
            subtitleTrackID: selectedSub?.isExternal == true ? nil : selectedSub?.id,
            externalSubtitleURL: selectedExtURL
        )
        pendingRollbackTracks = nil

        loadGeneration &+= 1
        let gen = loadGeneration
        activeEngineGeneration = gen

        // Switch engineKind BEFORE stopping mpv so any late mpv stop/EOF events are ignored.
        isUsingAVHandoff = true
        loaded = false
        buffering = true
        isStalled = false
        engineKind = .avPlayer
        videoSurfaceView = avSurface
        pendingStartPiPOnAVReady = startPiP
        mpvEngine?.stop()

        openAVPlayer(
            url: rawURL,
            headers: source.headers,
            startSeconds: resumeAt,
            generation: gen,
            startPaused: wasPaused
        )
        armAVHandoffWatchdog(generation: gen)
        return true
    }

    private func armAVHandoffWatchdog(generation: UInt64) {
        avHandoffWatchdogTask?.cancel()
        avHandoffWatchdogTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(12))
            guard let self,
                  !Task.isCancelled,
                  !self.closed,
                  self.isUsingAVHandoff,
                  self.loadGeneration == generation,
                  self.activeEngineGeneration == generation,
                  !self.loaded
            else { return }
            self.recoverFromAVHandoffFailure(reason: "AVPlayer handoff timed out")
        }
    }

    /// Returns a handed-off `AVPlayer` AirPlay/PiP session back to `libmpv` at the current position.
    public func returnFromAVHandoffToLibmpv() {
        guard !closed, isUsingAVHandoff, let mpvEngine else { return }
        let resumeAt = max(0, (loaded && seekTarget == nil) ? position : (handoffResumePosition ?? position))
        let wasPaused = paused
        let url = resolvedStreamURL ?? activeSource?.url
        let headers = activeSource?.headers ?? []
        pendingRollbackTracks = handoffTrackSnapshot
        handoffResumePosition = nil
        handoffTrackSnapshot = nil

        avHandoffWatchdogTask?.cancel()
        avHandoffWatchdogTask = nil
        pipStartTask?.cancel()
        pipStartTask = nil
        pendingStartPiPOnAVReady = false
        isUsingAVHandoff = false
        isExternalPlaybackActive = false
        teardownAVPlayer()

        loadGeneration &+= 1
        let gen = loadGeneration
        activeEngineGeneration = gen
        engineKind = .libmpv
        videoSurfaceView = mpvEngine.surfaceView
        isPiPSupported = AVPictureInPictureController.isPictureInPictureSupported()
        loaded = false
        buffering = true
        isStalled = false
        seekTarget = nil
        seekIssuedAt = nil
        clock.position = resumeAt
        tracks = []
        tracksChosen = false

        guard let url else { return }
        let keptAppearance = subtitleAppearance
        let fields = headerFields(headers: headers)
        armStartupWatchdog(generation: gen, isLocalFile: isCurrentSourceLocal)
        mpvEngine.loadURL(url, headers: fields, startSeconds: resumeAt)
        applyTune(tune)
        applySubtitlePreferences()
        applySubtitleAppearance(keptAppearance)
        applyEngineVolume(volume)
        mpvEngine.setSpeed(effectiveSpeed)
        if wasPaused {
            mpvEngine.setPaused(true)
        }
        updateNowPlaying()
    }

    private func attemptPendingPiPStart(generation: UInt64) {
        pipStartTask?.cancel()
        pipStartTask = Task { @MainActor [weak self] in
            for _ in 0..<25 {
                guard let self,
                      !Task.isCancelled,
                      !self.closed,
                      self.pendingStartPiPOnAVReady,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation
                else { return }
                if let pip = self.pipController, pip.isPictureInPicturePossible {
                    self.pendingStartPiPOnAVReady = false
                    pip.startPictureInPicture()
                    return
                }
                try? await Task.sleep(for: .milliseconds(100))
            }
            guard let self, !Task.isCancelled, !self.closed, self.pendingStartPiPOnAVReady else { return }
            self.pendingStartPiPOnAVReady = false
            self.handlePiPStartFailed()
        }
    }

    private func recoverFromAVHandoffFailure(reason: String?) {
        _ = reason
        guard isUsingAVHandoff else { return }
        showHandoffNotice(
            PolarL10n.string("apple_player.streamUnsupportedAirPlayPip", defaultValue: "This stream format isn't supported by Apple AirPlay/PiP.")
        )
        returnFromAVHandoffToLibmpv()
    }

    private func showHandoffNotice(_ message: String) {
        handoffStatusMessage = message
        handoffNoticeTask?.cancel()
        handoffNoticeTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(4))
            guard let self, !Task.isCancelled else { return }
            self.handoffStatusMessage = nil
        }
    }

    private static func resolvePlayableURL(_ raw: String) -> URL? {
        if raw.hasPrefix("/") {
            return URL(fileURLWithPath: raw)
        }
        return URL(string: raw)
    }

    private static func isAVPlayerFriendlyForAutoAirPlay(urlString: String, headers: [Header]) -> Bool {
        guard headers.isEmpty, let url = resolvePlayableURL(urlString) else { return false }
        let ext = url.pathExtension.lowercased()
        return ext == "m3u8" || ext == "mp4" || ext == "m4v" || ext == "mov"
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
                let nextRemaining = Self.safeInt(ceil(rem))
                if self.sleepTimerRemainingSeconds != nextRemaining {
                    self.sleepTimerRemainingSeconds = nextRemaining
                }

                // Smooth audio fade-out over the final 30 seconds.
                if rem <= 30, rem > 0 {
                    if self.sleepOriginalVolume == nil {
                        self.sleepOriginalVolume = self.volume
                    }
                    let baseVol = self.sleepOriginalVolume ?? self.volume
                    self.applyEngineVolume(baseVol * max(0, min(1, rem / 30.0)))
                } else if rem > 30 {
                    self.restoreSleepVolumeIfNeeded()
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

    private static let mpvStatsPropertyNames: [String] = [
        "file-format",
        "video-codec",
        "video-params/w",
        "video-params/h",
        "estimated-vf-fps",
        "container-fps",
        "video-params/pixelformat",
        "video-params/primaries",
        "video-params/gamma",
        "hwdec-current",
        "video-bitrate",
        "audio-codec-name",
        "audio-params/channel-count",
        "audio-params/samplerate",
        "audio-bitrate",
        "demuxer-cache-duration",
        "frame-drop-count",
        "decoder-frame-drop-count",
        "avsync",
    ]

    private var currentSourceLabel: String? {
        activeRequest.map { req in
            let parts = [req.source.addon, req.source.label].filter { !$0.isEmpty }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        } ?? nil
    }

    /// Returns the latest playback telemetry without blocking `@MainActor`.
    /// On `libmpv`, schedules an off-main property read and returns the most recently cached snapshot.
    /// For fresh awaited telemetry, prefer `collectStatsAsync()`.
    public func collectStats() -> PlayerStatsSnapshot {
        if let mpvEngine = activeMpvEngine {
            if !mpvStatsInFlight {
                mpvStatsInFlight = true
                let gen = activeEngineGeneration
                mpvEngine.readStringProperties(Self.mpvStatsPropertyNames) { [weak self] values in
                    Task { @MainActor in
                        guard let self else { return }
                        self.mpvStatsInFlight = false
                        guard !self.closed, self.engineKind == .libmpv, self.activeEngineGeneration == gen else { return }
                        self.cachedMpvStats = self.buildMpvStatsSnapshot(from: values)
                    }
                }
            }
            if let cached = cachedMpvStats {
                return PlayerStatsSnapshot(
                    engine: cached.engine,
                    container: cached.container,
                    videoCodec: cached.videoCodec,
                    resolution: cached.resolution,
                    fps: cached.fps,
                    pixelFormat: cached.pixelFormat,
                    colorSpace: cached.colorSpace,
                    hwdec: cached.hwdec,
                    videoBitrateKbps: cached.videoBitrateKbps,
                    audioCodec: cached.audioCodec,
                    audioChannels: cached.audioChannels,
                    audioSampleRateHz: cached.audioSampleRateHz,
                    audioBitrateKbps: cached.audioBitrateKbps,
                    cacheSeconds: cached.cacheSeconds,
                    droppedFrames: cached.droppedFrames,
                    decoderDroppedFrames: cached.decoderDroppedFrames,
                    avSyncMs: cached.avSyncMs,
                    speed: effectiveSpeed,
                    sourceLabel: currentSourceLabel,
                    isExternalPlayback: isExternalPlaybackActive,
                    isPiP: isPiPActive
                )
            }
            return PlayerStatsSnapshot(
                engine: .libmpv,
                hwdec: tune.hwdec ? "videotoolbox-copy" : "software",
                cacheSeconds: max(0, bufferedPosition - position),
                speed: effectiveSpeed,
                sourceLabel: currentSourceLabel,
                isExternalPlayback: isExternalPlaybackActive,
                isPiP: isPiPActive
            )
        } else {
            if let item = avPlayer?.currentItem, avTrackMetadataItemId != ObjectIdentifier(item) {
                scheduleAVMetadataLoad(for: item, generation: activeEngineGeneration)
            }
            return buildAVStatsSnapshot()
        }
    }

    /// Asynchronously fetches fresh playback telemetry off the main thread (`PolarMpvEngine` stats queue
    /// or `AVAssetTrack` format descriptions).
    public func collectStatsAsync() async -> PlayerStatsSnapshot {
        if let mpvEngine = activeMpvEngine {
            let gen = activeEngineGeneration
            let values: [String: String] = await withCheckedContinuation { continuation in
                mpvEngine.readStringProperties(Self.mpvStatsPropertyNames) { dict in
                    continuation.resume(returning: dict)
                }
            }
            let snapshot = buildMpvStatsSnapshot(from: values)
            if !closed, engineKind == .libmpv, activeEngineGeneration == gen {
                cachedMpvStats = snapshot
            }
            return snapshot
        } else {
            if let item = avPlayer?.currentItem, avTrackMetadataItemId != ObjectIdentifier(item) {
                let meta = await loadAVTrackMetadata(for: item)
                if !closed, avPlayer?.currentItem === item {
                    avTrackMetadata = meta
                    avTrackMetadataItemId = ObjectIdentifier(item)
                }
            }
            return buildAVStatsSnapshot()
        }
    }

    private func buildMpvStatsSnapshot(from values: [String: String]) -> PlayerStatsSnapshot {
        func str(_ name: String) -> String? {
            guard let s = values[name], !s.isEmpty else { return nil }
            return s
        }
        func dbl(_ name: String) -> Double? {
            guard let v = str(name).flatMap(Double.init), v.isFinite else { return nil }
            return v
        }
        func intVal(_ name: String) -> Int? {
            dbl(name).flatMap(Self.safeInt)
        }

        let res: String? = if let w = intVal("video-params/w"), let h = intVal("video-params/h"), w > 0, h > 0 {
            "\(w)×\(h)"
        } else {
            nil
        }
        let fpsVal = dbl("estimated-vf-fps") ?? dbl("container-fps")
        let fps = fpsVal.map { String(format: "%.2f fps", $0) }
        let primaries = str("video-params/primaries")
        let gamma = str("video-params/gamma")
        let colorSpace: String? = {
            let items = [primaries, gamma].compactMap { $0 }
            return items.isEmpty ? nil : items.joined(separator: " / ")
        }()
        let chText = intVal("audio-params/channel-count").flatMap(Self.channelCountLabel)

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
            sourceLabel: currentSourceLabel,
            isExternalPlayback: isExternalPlaybackActive,
            isPiP: isPiPActive
        )
    }

    private func buildAVStatsSnapshot() -> PlayerStatsSnapshot {
        let item = avPlayer?.currentItem
        let meta: AVTrackMetadata? = if let item, avTrackMetadataItemId == ObjectIdentifier(item) {
            avTrackMetadata
        } else {
            nil
        }
        let size = item?.presentationSize ?? .zero
        let presentationRes: String? = {
            guard size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0,
                  let w = Self.safeInt(Double(size.width)),
                  let h = Self.safeInt(Double(size.height))
            else { return nil }
            return "\(w)×\(h)"
        }()
        let event = item?.accessLog()?.events.last
        let kbps = event.flatMap { ev -> Int? in
            if ev.indicatedBitrate.isFinite, ev.indicatedBitrate > 0 {
                return Self.safeInt(ev.indicatedBitrate / 1000.0)
            }
            if ev.observedBitrate.isFinite, ev.observedBitrate > 0 {
                return Self.safeInt(ev.observedBitrate / 1000.0)
            }
            return nil
        }
        return PlayerStatsSnapshot(
            engine: .avPlayer,
            container: meta?.container ?? "AVFoundation",
            videoCodec: meta?.videoCodec,
            resolution: presentationRes ?? meta?.resolution,
            fps: meta?.fps,
            pixelFormat: nil,
            colorSpace: nil,
            hwdec: "VideoToolbox (AVFoundation)",
            videoBitrateKbps: kbps,
            audioCodec: meta?.audioCodec,
            audioChannels: meta?.audioChannels,
            audioSampleRateHz: meta?.audioSampleRateHz,
            audioBitrateKbps: meta?.audioBitrateKbps,
            cacheSeconds: max(0, bufferedPosition - position),
            droppedFrames: event?.numberOfDroppedVideoFrames ?? 0,
            decoderDroppedFrames: 0,
            avSyncMs: nil,
            speed: effectiveSpeed,
            sourceLabel: currentSourceLabel,
            isExternalPlayback: isExternalPlaybackActive,
            isPiP: isPiPActive
        )
    }

    private func scheduleAVMetadataLoad(for item: AVPlayerItem, generation: UInt64) {
        let itemId = ObjectIdentifier(item)
        guard avTrackMetadataItemId != itemId else { return }
        avMetadataLoadTask?.cancel()
        avMetadataLoadTask = Task { @MainActor [weak self] in
            guard let self,
                  !self.closed,
                  self.activeEngineGeneration == generation,
                  self.loadGeneration == generation
            else { return }
            let meta = await self.loadAVTrackMetadata(for: item)
            guard !Task.isCancelled,
                  !self.closed,
                  self.avPlayer?.currentItem === item
            else { return }
            self.avTrackMetadata = meta
            self.avTrackMetadataItemId = itemId
        }
    }

    private func loadAVTrackMetadata(for item: AVPlayerItem) async -> AVTrackMetadata {
        let asset = item.asset
        let container: String? = {
            guard let urlAsset = asset as? AVURLAsset else { return "AVFoundation" }
            switch urlAsset.url.pathExtension.lowercased() {
            case "m3u8", "m3u": return "HLS"
            case "mp4", "m4v": return "MP4"
            case "mov": return "QuickTime"
            case "ts", "m2ts": return "MPEG-TS"
            case "mkv": return "Matroska"
            case "webm": return "WebM"
            default: return "AVFoundation"
            }
        }()

        var videoCodec: String?
        var resolution: String?
        var fps: String?
        if let videoTracks = try? await asset.loadTracks(withMediaType: .video),
           let vTrack = videoTracks.first {
            if let descs = try? await vTrack.load(.formatDescriptions), let first = descs.first {
                videoCodec = Self.fourCCVideoLabel(CMFormatDescriptionGetMediaSubType(first))
            }
            if let natural = try? await vTrack.load(.naturalSize) {
                let transform = (try? await vTrack.load(.preferredTransform)) ?? .identity
                let transformed = natural.applying(transform)
                let wVal = abs(Double(transformed.width))
                let hVal = abs(Double(transformed.height))
                if wVal > 0, hVal > 0, let w = Self.safeInt(wVal), let h = Self.safeInt(hVal) {
                    resolution = "\(w)×\(h)"
                }
            }
            if let nominal = try? await vTrack.load(.nominalFrameRate), nominal.isFinite, nominal > 0 {
                fps = String(format: "%.2f fps", nominal)
            }
        }

        var audioCodec: String?
        var audioChannels: String?
        var audioSampleRateHz: Int?
        var audioBitrateKbps: Int?
        if let audioTracks = try? await asset.loadTracks(withMediaType: .audio),
           let aTrack = audioTracks.first {
            if let descs = try? await aTrack.load(.formatDescriptions), let first = descs.first {
                audioCodec = Self.fourCCAudioLabel(CMFormatDescriptionGetMediaSubType(first))
                if let asbdPtr = CMAudioFormatDescriptionGetStreamBasicDescription(first) {
                    let asbd = asbdPtr.pointee
                    if asbd.mSampleRate.isFinite, asbd.mSampleRate > 0 {
                        audioSampleRateHz = Self.safeInt(asbd.mSampleRate)
                    }
                    if asbd.mChannelsPerFrame > 0 {
                        audioChannels = Self.channelCountLabel(Int(asbd.mChannelsPerFrame))
                    }
                }
            }
            if let rate = try? await aTrack.load(.estimatedDataRate), rate.isFinite, rate > 0 {
                audioBitrateKbps = Self.safeInt(Double(rate) / 1000.0)
            }
        }

        return AVTrackMetadata(
            container: container,
            videoCodec: videoCodec,
            resolution: resolution,
            fps: fps,
            audioCodec: audioCodec,
            audioChannels: audioChannels,
            audioSampleRateHz: audioSampleRateHz,
            audioBitrateKbps: audioBitrateKbps
        )
    }

    private static func channelCountLabel(_ count: Int) -> String? {
        switch count {
        case 1: PolarL10n.string("apple_player.channelMono", defaultValue: "Mono")
        case 2: PolarL10n.string("apple_player.channelStereo20", defaultValue: "Stereo (2.0)")
        case 6: "5.1"
        case 8: "7.1"
        case let n where n > 0: PolarL10n.format("apple_player.channelCountSpaced", defaultValue: "%1$lld ch", Int64(n))
        default: nil
        }
    }

    private static func fourCCString(_ code: FourCharCode) -> String {
        let bytes: [UInt8] = [
            UInt8((code >> 24) & 0xFF),
            UInt8((code >> 16) & 0xFF),
            UInt8((code >> 8) & 0xFF),
            UInt8(code & 0xFF),
        ]
        return String(decoding: bytes, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func fourCCVideoLabel(_ code: FourCharCode) -> String? {
        let raw = fourCCString(code)
        switch raw.lowercased() {
        case "hvc1", "hev1": return "HEVC"
        case "dvh1", "dvhe": return "Dolby Vision (HEVC)"
        case "avc1", "avc3": return "H.264"
        case "av01": return "AV1"
        case "vp09", "vp90": return "VP9"
        case "mp4v": return "MPEG-4"
        case "apch", "apcn", "apcs", "apco", "ap4h", "ap4x": return "ProRes"
        default: return raw.isEmpty ? nil : raw
        }
    }

    private static func fourCCAudioLabel(_ code: FourCharCode) -> String? {
        let raw = fourCCString(code)
        switch raw.lowercased() {
        case "aac", "aach", "aacp", "aace", "aacl", "mp4a": return "AAC"
        case "ec-3": return "E-AC-3"
        case "ac-3": return "AC-3"
        case "alac": return "ALAC"
        case "flac": return "FLAC"
        case "opus": return "Opus"
        case ".mp3": return "MP3"
        case "lpcm": return "PCM"
        case "mlpa": return "TrueHD"
        default: return raw.isEmpty ? nil : raw
        }
    }

    /// Redacted playback diagnostic summary safe for clipboard sharing (zero URLs, tokens, paths, or LAN IPs).
    public func redactedErrorReport() -> String {
        let addon = SourceRedactor.maskText(CoreDiagnostics.redact(activeRequest?.source.addon ?? "unknown"))
        let label = SourceRedactor.maskText(CoreDiagnostics.redact(activeRequest?.source.label ?? "unknown"))
        let kind = activeRequest?.card.kind ?? "unknown"
        let err = SourceRedactor.maskText(CoreDiagnostics.redact(errorMessage ?? "none"))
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
        return CoreDiagnostics.redact(lines.joined(separator: "\n"))
    }

    private func makeProgressResume() -> (client: PolarClient, entry: Resume)? {
        let pos = clock.position
        let dur = clock.duration
        guard let client,
              let req = activeRequest,
              !req.card.id.hasPrefix("local:"),
              !req.videoId.hasPrefix("local:"),
              dur.isFinite,
              pos.isFinite,
              dur > 30,
              pos > 5
        else { return nil }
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
            position: pos,
            duration: dur,
            streamJson: req.source.streamJson,
            updatedAt: 0
        )
        return (client, entry)
    }

    public func saveProgressNow(flush: Bool = false) {
        guard let payload = makeProgressResume() else { return }
        lastAutoSavedVideoId = payload.entry.videoId
        lastAutoSavedPosition = payload.entry.position
        let client = payload.client
        let entry = payload.entry
        #if os(iOS)
        let bgTask: ProgressFlushBackgroundTask? = flush ? ProgressFlushBackgroundTask() : nil
        bgTask?.begin()
        #endif
        // Persist progress off MainActor on a serial FIFO queue so periodic 5-second saves,
        // pauses, and dismissals never drop playback or UI frames.
        Self.progressSaveQueue.async {
            try? client.saveProgress(resume: entry)
            if flush {
                try? client.flush()
            }
            #if os(iOS)
            bgTask?.end()
            #endif
        }
    }

    /// Builds a completed `Resume` snapshot (`position == duration`) for the currently playing item,
    /// used when auto-advancing from credits so the finished episode is recorded as watched.
    public func makeCompletedResume() -> Resume? {
        guard let req = activeRequest,
              !req.card.id.hasPrefix("local:"),
              !req.videoId.hasPrefix("local:")
        else { return nil }
        let dur = (clock.duration.isFinite && clock.duration > 30)
            ? clock.duration
            : max(clock.position, req.runtimeSec ?? 0)
        guard dur.isFinite, dur > 30 else { return nil }
        return Resume(
            metaId: req.card.id,
            videoId: req.videoId,
            kind: req.card.kind,
            name: req.card.name,
            poster: req.card.poster,
            background: req.card.background,
            season: req.season,
            episode: req.episode,
            episodeTitle: req.episodeTitle,
            position: dur,
            duration: dur,
            streamJson: req.source.streamJson,
            updatedAt: 0
        )
    }

    public func close() {
        guard !closed else { return }
        loadGeneration &+= 1
        activeEngineGeneration = 0
        closed = true
        saveProgressNow(flush: true)
        loadTask?.cancel()
        hydrationTask?.cancel()
        startupWatchdogTask?.cancel()
        stallWatchdogTask?.cancel()
        saveTask?.cancel()
        upNextTask?.cancel()
        previewTask?.cancel()
        avTrackLoadTask?.cancel()
        avMetadataLoadTask?.cancel()
        pipStartTask?.cancel()
        avHandoffWatchdogTask?.cancel()
        handoffNoticeTask?.cancel()
        autoSkipNoticeTask?.cancel()
        sleepTask?.cancel()
        loadTask = nil
        hydrationTask = nil
        hydrationStartedForVideoId = nil
        startupWatchdogTask = nil
        stallWatchdogTask = nil
        saveTask = nil
        upNextTask = nil
        previewTask = nil
        avTrackLoadTask = nil
        avMetadataLoadTask = nil
        pipStartTask = nil
        avHandoffWatchdogTask = nil
        handoffResumePosition = nil
        handoffTrackSnapshot = nil
        pendingRollbackTracks = nil
        handoffNoticeTask = nil
        autoSkipNoticeTask = nil
        sleepTask = nil
        pendingStartPiPOnAVReady = false
        isUsingAVHandoff = false
        isExternalPlaybackActive = false
        isStalled = false
        isLoadingExternalSubtitles = false
        handoffStatusMessage = nil
        cachedMpvStats = nil
        mpvStatsInFlight = false
        avTrackMetadata = nil
        avTrackMetadataItemId = nil
        resolvedStreamURL = nil
        restoreSleepVolumeIfNeeded()

        if let mpvEngine {
            mpvEngine.close()
            self.mpvEngine = nil
        }
        teardownAVPlayer()
        mediaSession.deactivate()
        mediaSession.clearHandlers()
        onRequestNextEpisode = nil
        onRequestPreviousEpisode = nil
        Task {
            await ImagePipeline.shared.cancelFullResolutionPrefetches()
        }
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
        if let mpvEngine = activeMpvEngine {
            let fields = headerFields(headers: headers)
            mpvEngine.loadURL(url, headers: fields, startSeconds: startSeconds)
            applyTune(tune)
            applySubtitleAppearance(subtitleAppearance)
        } else {
            openAVPlayer(url: url, headers: headers, startSeconds: startSeconds, generation: generation)
        }
    }

    private func openAVPlayer(
        url: String,
        headers: [Header],
        startSeconds: Double,
        generation: UInt64,
        startPaused: Bool = false
    ) {
        teardownAVPlayer()
        guard let parsed = Self.resolvePlayableURL(url) else {
            let invalidMsg = PolarL10n.string("apple_player.invalidStreamUrl", defaultValue: "Invalid stream URL")
            if isUsingAVHandoff {
                recoverFromAVHandoffFailure(reason: invalidMsg)
            } else {
                handleEngineFailure(invalidMsg)
            }
            return
        }
        var headerMap: [String: String] = [:]
        for field in headerFields(headers: headers) {
            guard let sep = field.firstIndex(of: ":") else { continue }
            let name = field[..<sep].trimmingCharacters(in: .whitespacesAndNewlines)
            let value = field[field.index(after: sep)...].trimmingCharacters(in: .whitespacesAndNewlines)
            if !name.isEmpty {
                headerMap[name] = value
            }
        }
        let asset = AVURLAsset(
            url: parsed,
            options: headerMap.isEmpty ? nil : ["AVURLAssetHTTPHeaderFieldsKey": headerMap]
        )
        let item = AVPlayerItem(asset: asset)
        applyAVSubtitleStyleRules(to: item)
        let player = AVPlayer(playerItem: item)
        player.allowsExternalPlayback = true
        player.usesExternalPlaybackWhileExternalScreenIsActive = true
        player.defaultRate = Float(effectiveSpeed)
        avPlayer = player
        avSurface.playerLayer.player = player
        applyTune(tune)
        applyEngineVolume(volume)

        if pipController == nil {
            configureAVPictureInPicture()
        }

        if startSeconds > 0.5 {
            seekTarget = startSeconds
            seekIssuedAt = ContinuousClock.now
            clock.position = startSeconds
            let targetTime = CMTime(seconds: startSeconds, preferredTimescale: 600)
            Self.seekAVPlayer(player, to: targetTime) { [weak self] _ in
                Task { @MainActor in
                    guard let self,
                          self.activeEngineGeneration == generation,
                          self.seekTarget == startSeconds
                    else { return }
                    self.seekTarget = nil
                    self.seekIssuedAt = nil
                    if self.loaded {
                        self.handoffResumePosition = nil
                    }
                }
            }
        }
        if startPaused {
            player.pause()
            paused = true
        } else {
            player.play()
            player.rate = Float(effectiveSpeed)
            paused = false
        }
        isExternalPlaybackActive = player.isExternalPlaybackActive

        avStatusObservation = Self.observeItemStatus(item) { [weak self] status, errText in
            Task { @MainActor in
                guard let self,
                      !self.closed,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation
                else { return }
                if status == .failed {
                    if self.isUsingAVHandoff {
                        self.recoverFromAVHandoffFailure(reason: errText)
                    } else {
                        self.handleEngineFailure(
                            errText ?? PolarL10n.string("apple_player.avPlayerFailedOpen", defaultValue: "AVPlayer failed to open stream")
                        )
                    }
                } else if status == .readyToPlay, let currentItem = self.avPlayer?.currentItem {
                    let dur = currentItem.duration.seconds
                    if dur.isFinite, dur > 0 {
                        self.handleDuration(dur)
                        if !self.loaded {
                            self.handleLoaded()
                        }
                    }
                    self.applyAVSubtitleStyleRules(to: currentItem)
                    self.scheduleAVTrackLoad(for: currentItem, generation: generation)
                    self.scheduleAVMetadataLoad(for: currentItem, generation: generation)
                    if self.pendingStartPiPOnAVReady {
                        self.attemptPendingPiPStart(generation: generation)
                    }
                }
            }
        }

        avTimeControlStatusObservation = Self.observeTimeControlStatus(player) { [weak self] controlStatus in
            Task { @MainActor in
                guard let self,
                      !self.closed,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation
                else { return }
                switch controlStatus {
                case .paused:
                    self.handlePaused(true)
                    self.handleBuffering(false)
                case .waitingToPlayAtSpecifiedRate:
                    self.handlePaused(false)
                    self.handleBuffering(true)
                case .playing:
                    self.handlePaused(false)
                    self.handleBuffering(false)
                    if !self.loaded {
                        self.handleLoaded()
                    }
                @unknown default:
                    break
                }
            }
        }

        avRateObservation = Self.observeRate(player) { [weak self] rate, controlStatus in
            Task { @MainActor in
                guard let self,
                      !self.closed,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation
                else { return }
                if rate > 0 {
                    if self.paused {
                        self.handlePaused(false)
                    }
                } else if controlStatus == .paused {
                    if !self.paused {
                        self.handlePaused(true)
                    }
                }
            }
        }

        avExternalPlaybackObservation = Self.observeExternalPlayback(player) { [weak self] active in
            Task { @MainActor in
                guard let self,
                      !self.closed,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation
                else { return }
                self.handleExternalPlaybackChanged(active: active)
            }
        }

        let interval = CMTime(seconds: 0.5, preferredTimescale: 600)
        avTimeObserver = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { [weak self] time in
            Task { @MainActor in
                guard let self,
                      !self.closed,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation,
                      let currentPlayer = self.avPlayer,
                      let currentItem = currentPlayer.currentItem
                else { return }
                if currentItem.status == .failed {
                    let msg = currentItem.error?.localizedDescription
                        ?? PolarL10n.string("apple_player.avPlayerFailedOpen", defaultValue: "AVPlayer failed to open stream")
                    if self.isUsingAVHandoff {
                        self.recoverFromAVHandoffFailure(reason: msg)
                    } else {
                        self.handleEngineFailure(msg)
                    }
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
                let isWaiting = currentPlayer.timeControlStatus == .waitingToPlayAtSpecifiedRate
                    || (!self.paused && currentItem.isPlaybackBufferEmpty && !currentItem.isPlaybackLikelyToKeepUp)
                self.handleBuffering(isWaiting)
            }
        }
        avStallObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemPlaybackStalled,
            object: item,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                guard let self,
                      !self.closed,
                      self.activeEngineGeneration == generation,
                      self.loadGeneration == generation
                else { return }
                self.handleBuffering(true)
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
                if self.isUsingAVHandoff {
                    self.recoverFromAVHandoffFailure(reason: err)
                } else {
                    self.handleEngineFailure(
                        err ?? PolarL10n.string(
                            "apple_player.playbackNetworkOrDecodeError",
                            defaultValue: "Playback stopped due to a network or decoding error"
                        )
                    )
                }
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

        let activeLocale = PolarL10n.shared.locale
        if let audioGroup = try? await asset.loadMediaSelectionGroup(for: .audible) {
            let selected = item.currentMediaSelection.selectedMediaOption(in: audioGroup)
            for (idx, opt) in audioGroup.options.enumerated() {
                let id = idx + 1
                audioMap[id] = opt
                let lang = opt.extendedLanguageTag ?? opt.locale?.language.languageCode?.identifier
                built.append(PlaybackTrack(
                    id: id,
                    kind: "audio",
                    label: opt.displayName(with: activeLocale),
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
                    label: opt.displayName(with: activeLocale),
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

    private nonisolated static func observeTimeControlStatus(
        _ player: AVPlayer,
        handler: @escaping @Sendable (AVPlayer.TimeControlStatus) -> Void
    ) -> NSKeyValueObservation {
        player.observe(\.timeControlStatus, options: [.new]) { observedPlayer, _ in
            handler(observedPlayer.timeControlStatus)
        }
    }

    private nonisolated static func observeRate(
        _ player: AVPlayer,
        handler: @escaping @Sendable (Float, AVPlayer.TimeControlStatus) -> Void
    ) -> NSKeyValueObservation {
        player.observe(\.rate, options: [.new]) { observedPlayer, _ in
            handler(observedPlayer.rate, observedPlayer.timeControlStatus)
        }
    }

    private nonisolated static func observeExternalPlayback(
        _ player: AVPlayer,
        handler: @escaping @Sendable (Bool) -> Void
    ) -> NSKeyValueObservation {
        player.observe(\.isExternalPlaybackActive, options: [.new]) { observedPlayer, _ in
            handler(observedPlayer.isExternalPlaybackActive)
        }
    }

    private func teardownAVPlayer() {
        avTrackLoadTask?.cancel()
        avTrackLoadTask = nil
        avMetadataLoadTask?.cancel()
        avMetadataLoadTask = nil
        pipStartTask?.cancel()
        pipStartTask = nil
        avTrackMetadata = nil
        avTrackMetadataItemId = nil
        avStatusObservation?.invalidate()
        avStatusObservation = nil
        avTimeControlStatusObservation?.invalidate()
        avTimeControlStatusObservation = nil
        avRateObservation?.invalidate()
        avRateObservation = nil
        avExternalPlaybackObservation?.invalidate()
        avExternalPlaybackObservation = nil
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
        if let stallObs = avStallObserver {
            NotificationCenter.default.removeObserver(stallObs)
        }
        avStallObserver = nil
        avAudioOptions.removeAll()
        avSubtitleOptions.removeAll()
        avPlayer?.pause()
        avPlayer = nil
        avSurface.playerLayer.player = nil
        pipController?.delegate = nil
        pipController = nil
        isPiPActive = false
        isExternalPlaybackActive = false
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
        mediaSession.onPreviousTrack = { [weak self] in self?.onRequestPreviousEpisode?() }
        mediaSession.onChangePlaybackRate = { [weak self] rate in self?.setSpeed(rate) }
        mediaSession.onMediaServicesReset = { [weak self] in self?.handleMediaServicesReset() }
        mediaSession.onAirPlayRouteChanged = { [weak self] hasAirPlay in self?.handleAirPlayRouteChanged(hasAirPlay) }
    }

    private func startProgressAutoSave() {
        saveTask?.cancel()
        saveTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(5))
                guard let self, !self.closed else { break }
                if !self.paused {
                    let videoId = self.activeRequest?.videoId
                    let currentPos = self.clock.position
                    let movedEnough = videoId != self.lastAutoSavedVideoId
                        || abs(currentPos - self.lastAutoSavedPosition) >= 1.0
                    if movedEnough {
                        self.saveProgressNow()
                    }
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
            buffering: buffering,
            artworkURL: req.card.poster ?? req.card.background,
            hasNextTrack: req.nextEpisode != nil,
            hasPreviousTrack: req.previousEpisode != nil,
            keepScreenAwake: !paused && !ended && errorMessage == nil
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
            await ImagePipeline.shared.prefetchFullResolution(urls: Array(firstSheets))
        }
    }

    private func refreshDynamicOverlays() {
        let pos = clock.position
        let dur = clock.duration
        let segments = mergedSkipSegments ?? skipSegments
        let canOfferUpNext = preferences.autoplayNext
            && activeRequest?.nextEpisode != nil
            && !upNextDismissed
            && sleepTimerChoice != .endOfEpisode
            && !sleepTimerEnded
        let includeCredits = !canOfferUpNext

        let nextSkip = SkipSegmentHit.active(at: pos, in: segments, includeCredits: includeCredits)
        if activeSkip != nextSkip {
            activeSkip = nextSkip
        }
        let inPostCredits = segments?.postCredits.map { pos >= $0.start && pos < $0.end } ?? false
        if inPostCreditsWindow != inPostCredits {
            inPostCreditsWindow = inPostCredits
        }
        if !suppressAutoSkip,
           let hit = nextSkip,
           (hit.kind == .intro || hit.kind == .recap),
           !autoSkipped.contains(hit.startSeconds) {
            let wanted = hit.kind == .intro ? preferences.autoSkipIntro : preferences.autoSkipRecap
            if wanted {
                autoSkipped.insert(hit.startSeconds)
                seek(to: hit.endSeconds + 0.05)
                showAutoSkipNotice(
                    hit.kind == .intro
                        ? PolarL10n.string("apple_player.introSkipped", defaultValue: "Intro skipped")
                        : PolarL10n.string("apple_player.recapSkipped", defaultValue: "Recap skipped")
                )
                return
            }
        }
        let hasPostCredits = segments?.postCredits != nil
        let beforePostCreditsEnd = segments?.postCredits.map { pos < $0.end } ?? false
        let nearOutro = !hasPostCredits && (segments?.outro.map { pos >= $0.start } ?? false)
        let nearEnd = !inPostCredits && !beforePostCreditsEnd && dur > 120 && (dur - pos) <= 15
        if (nearOutro || nearEnd) && activeSkip == nil {
            if canOfferUpNext, preferences.nextUpAtCredits, upNextRemaining == nil {
                startUpNextCountdown()
            }
        } else if !ended, upNextTask != nil || upNextRemaining != nil {
            upNextTask?.cancel()
            upNextTask = nil
            if upNextRemaining != nil {
                upNextRemaining = nil
            }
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
        if abs(clock.position - value) > 0.0005 || (value == 0 && clock.position != 0) {
            clock.position = value
        }
        refreshDynamicOverlays()
    }

    fileprivate func handleDuration(_ value: Double) {
        guard isAcceptingEngineEvents, value.isFinite, value >= 0 else { return }
        if isSuspectedPlaceholderClip(duration: value) {
            if failoverFromCurrentSource(
                reason: PolarL10n.string("apple_player.placeholderErrorClip", defaultValue: "This source returned a placeholder error clip.")
            ) {
                return
            }
        }
        let changed = abs(clock.duration - value) > 0.5
        if abs(clock.duration - value) > 0.01 || (clock.duration == 0 && value > 0) {
            clock.duration = value
        }
        let known = value > 0
        if hasKnownDuration != known {
            hasKnownDuration = known
        }
        if value >= 45, let src = activeSource {
            SourceReliabilityTracker.shared.recordSuccess(source: src)
        }
        if changed {
            rebuildMergedSkipSegments()
            fetchSeekPreviewsIfNeeded()
            updateNowPlaying()
        }
    }

    fileprivate func handleBufferedPosition(_ value: Double) {
        guard isAcceptingEngineEvents else { return }
        guard value.isFinite, value >= 0 else { return }
        if abs(clock.bufferedPosition - value) > 0.05 || (value == 0 && clock.bufferedPosition != 0) {
            clock.bufferedPosition = value
        }
    }

    fileprivate func handleSeeking(_ value: Bool) {
        guard isAcceptingEngineEvents else { return }
        if isSeeking != value {
            isSeeking = value
        }
    }

    fileprivate func handleSubtitleDelay(_ delaySeconds: Double) {
        guard isAcceptingEngineEvents, delaySeconds.isFinite else { return }
        let clamped = min(max(delaySeconds, -30.0), 30.0)
        if abs(subtitleAppearance.delaySeconds - clamped) > 0.005 {
            subtitleAppearance.delaySeconds = clamped
        }
    }

    fileprivate func handleAddSubtitleFailure(url: String, message: String) {
        _ = message
        guard isAcceptingEngineEvents else { return }
        if selectedExternalSubtitleURL == url {
            selectedExternalSubtitleURL = nil
        }
        showHandoffNotice(
            PolarL10n.string("apple_player.subtitleLoadFailed", defaultValue: "Couldn't load online subtitle.")
        )
    }

    fileprivate func handlePaused(_ value: Bool) {
        guard isAcceptingEngineEvents else { return }
        if value {
            stallWatchdogTask?.cancel()
            stallWatchdogTask = nil
            if isStalled {
                isStalled = false
            }
        }
        let changed = paused != value
        if changed {
            paused = value
            updateNowPlaying()
        }
    }

    fileprivate func handleBuffering(_ value: Bool) {
        guard isAcceptingEngineEvents else { return }
        let changed = buffering != value
        if changed {
            buffering = value
        }
        if value && loaded && !paused && !ended && !isCurrentSourceLocal {
            if stallWatchdogTask == nil {
                let gen = activeEngineGeneration
                stallWatchdogTask = Task { [weak self] in
                    try? await Task.sleep(for: .seconds(12))
                    guard let self,
                          !Task.isCancelled,
                          !self.closed,
                          self.activeEngineGeneration == gen,
                          self.loadGeneration == gen,
                          self.buffering,
                          self.loaded,
                          !self.paused,
                          !self.ended
                    else { return }
                    self.isStalled = true
                }
            }
        } else {
            stallWatchdogTask?.cancel()
            stallWatchdogTask = nil
            if isStalled {
                isStalled = false
            }
        }
        if changed {
            updateNowPlaying()
        }
    }

    fileprivate func handleTrackListJSON(_ json: String) {
        guard isAcceptingEngineEvents else { return }
        tracks = PlaybackTrack.parseMpvTrackList(json: json)
        if let selectedSub = tracks.first(where: { $0.kind == "sub" && $0.selected }) {
            if selectedSub.isExternal {
                selectedExternalSubtitleURL = selectedSub.externalFilename
            } else if pendingRollbackTracks == nil {
                selectedExternalSubtitleURL = nil
            }
        }
        if let rollback = pendingRollbackTracks,
           let mpvEngine = activeMpvEngine,
           tracks.contains(where: { $0.kind == "audio" }) {
            pendingRollbackTracks = nil
            tracksChosen = true
            if let aid = rollback.audioTrackID, tracks.contains(where: { $0.kind == "audio" && $0.id == aid }) {
                mpvEngine.selectAudioTrack(aid)
            }
            if let extURL = rollback.externalSubtitleURL {
                selectedExternalSubtitleURL = extURL
                if let existing = tracks.first(where: { $0.kind == "sub" && $0.externalFilename == extURL }) {
                    mpvEngine.selectSubtitleTrack(existing.id)
                } else {
                    mpvEngine.addSubtitleURL(extURL)
                }
            } else if let sid = rollback.subtitleTrackID, tracks.contains(where: { $0.kind == "sub" && $0.id == sid }) {
                selectedExternalSubtitleURL = nil
                mpvEngine.selectSubtitleTrack(sid)
            } else {
                selectedExternalSubtitleURL = nil
                mpvEngine.selectSubtitleTrack(0)
            }
        } else {
            chooseTracksIfNeeded()
        }
        if tune.dialogueBoost {
            let currentChannels = UInt8(min(max(tracks.first(where: { $0.kind == "audio" && $0.selected })?.channels ?? 2, 1), 8))
            if currentChannels != appliedAudioChannels {
                reapplyAudioTuneFilters(channels: currentChannels)
            }
        }
    }

    fileprivate func handleChapterListJSON(_ json: String) {
        guard isAcceptingEngineEvents else { return }
        chapters = PlaybackChapter.parseMpvChapterList(json: json)
        rebuildMergedSkipSegments()
    }

    fileprivate func handlePiPStateChanged(active: Bool) {
        isPiPActive = active
        if active {
            pendingStartPiPOnAVReady = false
            pipStartTask?.cancel()
            pipStartTask = nil
        } else if isUsingAVHandoff, !isExternalPlaybackActive, !pendingStartPiPOnAVReady {
            returnFromAVHandoffToLibmpv()
        }
    }

    fileprivate func handlePiPStartFailed() {
        isPiPActive = false
        pendingStartPiPOnAVReady = false
        pipStartTask?.cancel()
        pipStartTask = nil
        if isUsingAVHandoff, !isExternalPlaybackActive {
            showHandoffNotice(
                PolarL10n.string("apple_player.pipFailedToStart", defaultValue: "Picture in Picture couldn't start for this stream.")
            )
            returnFromAVHandoffToLibmpv()
        }
    }

    private func handleExternalPlaybackChanged(active: Bool) {
        let wasActive = isExternalPlaybackActive
        isExternalPlaybackActive = active
        updateNowPlaying()
        if wasActive && !active && isUsingAVHandoff && !isPiPActive && !pendingStartPiPOnAVReady {
            returnFromAVHandoffToLibmpv()
        }
    }

    private func handleAirPlayRouteChanged(_ hasAirPlay: Bool) {
        guard !closed, loaded else { return }
        if hasAirPlay {
            if engineKind == .libmpv, !isUsingAVHandoff {
                if canHandoffToAVPlayer,
                   let url = resolvedStreamURL ?? activeSource?.url,
                   Self.isAVPlayerFriendlyForAutoAirPlay(urlString: url, headers: activeSource?.headers ?? []) {
                    handoffToAVPlayerForExternalPlaybackOrPiP(startPiP: false)
                } else {
                    showHandoffNotice(
                        PolarL10n.string(
                            "apple_player.airPlayAudioOnlyNotice",
                            defaultValue: "AirPlay is streaming audio only for this format."
                        )
                    )
                }
            }
        } else if isUsingAVHandoff, !isExternalPlaybackActive, !isPiPActive, !pendingStartPiPOnAVReady {
            returnFromAVHandoffToLibmpv()
        }
    }

    private func handleMediaServicesReset() {
        guard !closed, loaded else { return }
        if engineKind == .avPlayer, let url = resolvedStreamURL ?? activeSource?.url {
            let resumeAt = max(0, position)
            let wasPaused = paused
            loadGeneration &+= 1
            let gen = loadGeneration
            activeEngineGeneration = gen
            openAVPlayer(
                url: url,
                headers: activeSource?.headers ?? [],
                startSeconds: resumeAt,
                generation: gen,
                startPaused: wasPaused
            )
        } else if let mpvEngine = activeMpvEngine {
            applyEngineVolume(volume)
            if !paused {
                mpvEngine.setPaused(false)
            }
        }
    }

    // MARK: Settings → Subtitles & Audio

    /// Picks the audio and subtitle tracks by the preferred languages, once per file (a track picked by hand
    /// afterwards stands): audio in `audioLanguage` when the file has it; subtitles in `subtitleLanguage`, or none
    /// when that's off, or (foreign-only) when the audio is already in that language.
    private func chooseTracksIfNeeded() {
        guard !tracksChosen, let mpvEngine = activeMpvEngine else { return }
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
        guard tracksChosen, !p.subtitleLanguage.isEmpty, let mpvEngine = activeMpvEngine else { return }
        let subs = tracks.filter { $0.kind == "sub" }
        if subs.contains(where: { PlayerPreferences.base($0.lang) == p.subtitleLanguage }) { return }
        let audioLang = overrideAudioLang
            ?? intendedAudioLanguage
            ?? PlayerPreferences.base(tracks.first { $0.kind == "audio" && $0.selected }?.lang)
        if p.subtitlesForeignOnly && audioLang == p.subtitleLanguage { return }
        if let ext = externalSubtitles.first(where: { PlayerPreferences.base($0.lang) == p.subtitleLanguage }) {
            selectedExternalSubtitleURL = ext.url
            if let existing = tracks.first(where: { $0.kind == "sub" && $0.externalFilename == ext.url }) {
                mpvEngine.selectSubtitleTrack(existing.id)
            } else {
                mpvEngine.addSubtitleURL(ext.url)
            }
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
            scale: Double(min(max(p.subtitleSize, 50), 200)) / 100,
            delaySeconds: min(max(p.subtitleDelay, -30.0), 30.0),
            verticalPosition: max(60, 95 - min(max(p.subtitleRaise, 0), 40))
        )
        guard let mpvEngine = activeMpvEngine else {
            if let item = avPlayer?.currentItem {
                applyAVSubtitleStyleRules(to: item)
            }
            return
        }
        applySubtitleAppearance(subtitleAppearance)

        func color(_ hex: String, alpha: Int) -> String {
            let clean = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#")).uppercased()
            let a = String(format: "%02X", min(max(alpha, 0), 255))
            return "#\(a)\(clean.count == 6 ? clean : "FFFFFF")"
        }
        let opacityAlpha = Int(Double(p.subtitleOpacity) * 2.55)
        mpvEngine.setProperty("sub-color", value: color(p.subtitleColor, alpha: opacityAlpha))
        let outlinePx: [String: String] = ["none": "0", "thin": "1.6", "medium": "2.6", "thick": "3.8"]
        mpvEngine.setProperty("sub-border-size", value: outlinePx[p.subtitleOutline] ?? "1.6")
        mpvEngine.setProperty("sub-border-color", value: color(p.subtitleOutlineColor, alpha: opacityAlpha))
        mpvEngine.setProperty("sub-shadow-offset", value: p.subtitleOutline == "none" && p.subtitleBackground == 0 ? "0" : "1")
        if p.subtitleBackground > 0 {
            mpvEngine.setProperty("sub-border-style", value: "background-box")
            mpvEngine.setProperty("sub-back-color", value: color("#000000", alpha: Int(Double(p.subtitleBackground) * 2.55)))
        } else {
            mpvEngine.setProperty("sub-border-style", value: "outline-and-shadow")
            mpvEngine.setProperty("sub-back-color", value: "#00000000")
        }
        mpvEngine.setProperty("sub-font", value: p.subtitleFontFace)
        mpvEngine.setProperty("sub-ass-override", value: p.subtitleFontFromSubtitles ? "scale" : "force")
    }

    private func applyAVSubtitleStyleRules(to item: AVPlayerItem) {
        let p = preferences
        func argbComponents(hex: String, alpha: Double) -> [NSNumber] {
            let clean = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#")).uppercased()
            var rgb: UInt64 = 0xFFFFFF
            if clean.count == 6, let parsed = UInt64(clean, radix: 16) {
                rgb = parsed
            }
            let r = Double((rgb >> 16) & 0xFF) / 255.0
            let g = Double((rgb >> 8) & 0xFF) / 255.0
            let b = Double(rgb & 0xFF) / 255.0
            let a = min(max(alpha, 0.0), 1.0)
            return [NSNumber(value: a), NSNumber(value: r), NSNumber(value: g), NSNumber(value: b)]
        }

        var attrs: [String: Any] = [:]
        let fgAlpha = Double(min(max(p.subtitleOpacity, 20), 100)) / 100.0
        attrs[kCMTextMarkupAttribute_ForegroundColorARGB as String] = argbComponents(hex: p.subtitleColor, alpha: fgAlpha)

        let bgAlpha = Double(min(max(p.subtitleBackground, 0), 100)) / 100.0
        if bgAlpha > 0 {
            attrs[kCMTextMarkupAttribute_BackgroundColorARGB as String] = argbComponents(hex: "#000000", alpha: bgAlpha)
        } else {
            attrs[kCMTextMarkupAttribute_BackgroundColorARGB as String] = [
                NSNumber(value: 0.0), NSNumber(value: 0.0), NSNumber(value: 0.0), NSNumber(value: 0.0),
            ]
        }

        let sizePct = min(max(p.subtitleSize, 50), 200)
        attrs[kCMTextMarkupAttribute_RelativeFontSize as String] = NSNumber(value: sizePct)

        let edgeStyle: CFString = p.subtitleOutline == "none"
            ? kCMTextMarkupCharacterEdgeStyle_None
            : kCMTextMarkupCharacterEdgeStyle_Uniform
        attrs[kCMTextMarkupAttribute_CharacterEdgeStyle as String] = edgeStyle as String

        if !p.subtitleFontFromSubtitles {
            attrs[kCMTextMarkupAttribute_FontFamilyName as String] = p.subtitleFontFace
        }

        let raisePct = min(max(p.subtitleRaise, 0), 40)
        if raisePct > 0 {
            let linePos = max(55, 95 - raisePct)
            attrs[kCMTextMarkupAttribute_OrthogonalLinePositionPercentageRelativeToWritingDirection as String] = NSNumber(value: linePos)
        }

        if let rule = AVTextStyleRule(textMarkupAttributes: attrs) {
            item.textStyleRules = [rule]
        }
    }

    fileprivate func handleLoaded() {
        guard isAcceptingEngineEvents else { return }
        startupWatchdogTask?.cancel()
        startupWatchdogTask = nil
        avHandoffWatchdogTask?.cancel()
        avHandoffWatchdogTask = nil
        stallWatchdogTask?.cancel()
        stallWatchdogTask = nil
        isStalled = false
        if duration > 0, isSuspectedPlaceholderClip(duration: duration) {
            if failoverFromCurrentSource(
                reason: PolarL10n.string("apple_player.placeholderErrorClip", defaultValue: "This source returned a placeholder error clip.")
            ) {
                return
            }
        }
        loaded = true
        buffering = false
        startupStage = ""
        failoverStatus = nil
        if seekTarget == nil {
            handoffResumePosition = nil
        }
        if let rollback = pendingRollbackTracks, let mpvEngine = activeMpvEngine {
            pendingRollbackTracks = nil
            if let extURL = rollback.externalSubtitleURL {
                selectedExternalSubtitleURL = extURL
                if let existing = tracks.first(where: { $0.kind == "sub" && $0.externalFilename == extURL }) {
                    mpvEngine.selectSubtitleTrack(existing.id)
                } else {
                    mpvEngine.addSubtitleURL(extURL)
                }
            } else if let sid = rollback.subtitleTrackID, tracks.contains(where: { $0.kind == "sub" && $0.id == sid }) {
                mpvEngine.selectSubtitleTrack(sid)
            }
        }
        if let src = activeSource, (duration <= 0 || duration >= 45) {
            SourceReliabilityTracker.shared.recordSuccess(source: src)
        }
        updateNowPlaying()
    }

    fileprivate func handleEOF() {
        guard isAcceptingEngineEvents else { return }
        stallWatchdogTask?.cancel()
        stallWatchdogTask = nil
        isStalled = false
        if isSuspectedPlaceholderClip(duration: duration) {
            if failoverFromCurrentSource(
                reason: PolarL10n.string("apple_player.placeholderErrorClip", defaultValue: "This source returned a placeholder error clip.")
            ) {
                return
            }
        }
        if clock.duration.isFinite, clock.duration > 0 {
            clock.position = clock.duration
        }
        ended = true
        buffering = false
        saveProgressNow(flush: true)
        updateNowPlaying()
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
        stallWatchdogTask?.cancel()
        stallWatchdogTask = nil
        isStalled = false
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
        updateNowPlaying()
    }
}
