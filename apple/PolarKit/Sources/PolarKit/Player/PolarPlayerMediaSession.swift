import AVFoundation
import Foundation
import MediaPlayer
import UIKit

/// Bridges non-Sendable MediaPlayer command tokens to the main thread for `deinit` cleanup.
private struct MediaSessionMainCleanupBox: @unchecked Sendable {
    let commands: [(MPRemoteCommand, Any)]
    let clearNowPlaying: Bool
    let resetIdleTimer: Bool
}

/// Thread-safe teardown holder so `PolarPlayerMediaSession.deinit` can clean up observers,
/// remote commands, Now Playing metadata, idle-timer lock, and audio session under Swift 6.
private final class MediaSessionCleanupState: @unchecked Sendable {
    private let lock = NSLock()
    private var active = false
    private var disabledIdleTimer = false
    private var observers: [NSObjectProtocol] = []
    private var commandTokens: [(MPRemoteCommand, Any)] = []
    private var artworkTask: Task<Void, Never>?

    func markActive() {
        lock.lock()
        active = true
        lock.unlock()
    }

    func noteIdleTimerDisabled(_ disabled: Bool) {
        lock.lock()
        if disabled {
            disabledIdleTimer = true
        }
        lock.unlock()
    }

    func setObservers(_ observers: [NSObjectProtocol]) {
        lock.lock()
        self.observers = observers
        lock.unlock()
    }

    func appendCommandToken(_ command: MPRemoteCommand, token: Any) {
        lock.lock()
        commandTokens.append((command, token))
        lock.unlock()
    }

    func setArtworkTask(_ task: Task<Void, Never>?) {
        lock.lock()
        let previous = artworkTask
        artworkTask = task
        lock.unlock()
        previous?.cancel()
    }

    func teardown(deactivateAudioSession: @escaping @Sendable () -> Void) {
        lock.lock()
        let wasActive = active
        let resetIdle = wasActive || disabledIdleTimer
        let obs = observers
        let cmds = commandTokens
        let art = artworkTask
        active = false
        disabledIdleTimer = false
        observers.removeAll()
        commandTokens.removeAll()
        artworkTask = nil
        lock.unlock()

        art?.cancel()
        for o in obs {
            NotificationCenter.default.removeObserver(o)
        }

        guard wasActive || resetIdle || !cmds.isEmpty else { return }
        let box = MediaSessionMainCleanupBox(
            commands: cmds,
            clearNowPlaying: wasActive,
            resetIdleTimer: resetIdle
        )
        let finishOnMain: @MainActor @Sendable () -> Void = {
            if box.resetIdleTimer {
                UIApplication.shared.isIdleTimerDisabled = false
            }
            for (cmd, token) in box.commands {
                cmd.removeTarget(token)
                cmd.isEnabled = false
            }
            if box.clearNowPlaying {
                MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
            }
        }
        if Thread.isMainThread {
            MainActor.assumeIsolated {
                finishOnMain()
            }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    finishOnMain()
                }
            }
        }
        if wasActive {
            deactivateAudioSession()
        }
    }
}

/// Manages `AVAudioSession`, headphone unplug & call interruptions, `MPNowPlayingInfoCenter`,
/// `MPRemoteCommandCenter` (Lock Screen, Control Center, AirPods), and screen wake lock.
@MainActor
public final class PolarPlayerMediaSession {
    public var onPlay: (() -> Void)?
    public var onPause: (() -> Void)?
    public var onTogglePause: (() -> Void)?
    public var onSkipForward: ((Double) -> Void)?
    public var onSkipBackward: ((Double) -> Void)?
    public var onSeekAbsolute: ((Double) -> Void)?
    public var onNextTrack: (() -> Void)?
    public var onPreviousTrack: (() -> Void)?
    public var onChangePlaybackRate: ((Double) -> Void)?
    public var onMediaServicesReset: (() -> Void)?
    public var onAirPlayRouteChanged: ((Bool) -> Void)?

    private var active = false
    private var isPlaying = false
    private var wasPlayingBeforeInterruption = false
    private var skipIntervalSeconds: Double = 10
    private let cleanup = MediaSessionCleanupState()

    private var cachedArtworkURL: String?
    private var cachedArtwork: MPMediaItemArtwork?
    private nonisolated static let audioSessionQueue = DispatchQueue(label: "polarity.audio-session", qos: .userInitiated)

    public init() {}

    deinit {
        cleanup.teardown(deactivateAudioSession: Self.deactivateAudioSessionAsync)
    }

    public func configureSkipInterval(_ seconds: Int) {
        let clamped = Double(max(5, seconds))
        skipIntervalSeconds = clamped
        guard active else { return }
        let center = MPRemoteCommandCenter.shared()
        let interval = [NSNumber(value: clamped)]
        center.skipForwardCommand.preferredIntervals = interval
        center.skipBackwardCommand.preferredIntervals = interval
    }

    public func activate() {
        guard !active else { return }
        active = true
        cleanup.markActive()
        wasPlayingBeforeInterruption = false

        configureAudioSession()

        let session = AVAudioSession.sharedInstance()
        let nc = NotificationCenter.default
        let routeObs = nc.addObserver(
            forName: AVAudioSession.routeChangeNotification,
            object: session,
            queue: .main
        ) { [weak self] note in
            let reasonRaw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
            let reason = reasonRaw.flatMap(AVAudioSession.RouteChangeReason.init(rawValue:))
            let hasAirPlay = AVAudioSession.sharedInstance().currentRoute.outputs.contains { $0.portType == .airPlay }
            Task { @MainActor in
                guard let self, self.active else { return }
                if reason == .oldDeviceUnavailable {
                    self.onPause?()
                }
                if reason == .newDeviceAvailable
                    || reason == .oldDeviceUnavailable
                    || reason == .routeConfigurationChange
                    || reason == .override
                    || reason == .categoryChange {
                    self.onAirPlayRouteChanged?(hasAirPlay)
                }
            }
        }
        let interruptObs = nc.addObserver(
            forName: AVAudioSession.interruptionNotification,
            object: session,
            queue: .main
        ) { [weak self] note in
            guard let typeRaw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                  let type = AVAudioSession.InterruptionType(rawValue: typeRaw)
            else { return }
            let optRaw = note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0
            let opts = AVAudioSession.InterruptionOptions(rawValue: optRaw)
            Task { @MainActor in
                guard let self else { return }
                switch type {
                case .began:
                    self.wasPlayingBeforeInterruption = self.isPlaying
                    self.onPause?()
                case .ended:
                    let shouldResume = self.wasPlayingBeforeInterruption && opts.contains(.shouldResume)
                    self.wasPlayingBeforeInterruption = false
                    Self.activateAudioSessionAsync { [weak self] in
                        Task { @MainActor in
                            guard let self, self.active, shouldResume else { return }
                            self.onPlay?()
                        }
                    }
                @unknown default:
                    break
                }
            }
        }
        let resetObs = nc.addObserver(
            forName: AVAudioSession.mediaServicesWereResetNotification,
            object: session,
            queue: .main
        ) { [weak self] _ in
            guard let strongSelf = self else { return }
            Self.activateAudioSessionAsync { [weak strongSelf] in
                Task { @MainActor in
                    guard let strongSelf, strongSelf.active else { return }
                    strongSelf.onMediaServicesReset?()
                }
            }
        }
        cleanup.setObservers([routeObs, interruptObs, resetObs])

        let center = MPRemoteCommandCenter.shared()
        register(center.playCommand) { [weak self] _ in
            Task { @MainActor in self?.onPlay?() }
            return .success
        }
        register(center.pauseCommand) { [weak self] _ in
            Task { @MainActor in self?.onPause?() }
            return .success
        }
        register(center.togglePlayPauseCommand) { [weak self] _ in
            Task { @MainActor in self?.onTogglePause?() }
            return .success
        }
        let interval = [NSNumber(value: skipIntervalSeconds)]
        center.skipForwardCommand.preferredIntervals = interval
        register(center.skipForwardCommand) { [weak self] event in
            let explicit = (event as? MPSkipIntervalCommandEvent)?.interval
            Task { @MainActor in
                guard let self else { return }
                self.onSkipForward?(explicit ?? self.skipIntervalSeconds)
            }
            return .success
        }
        center.skipBackwardCommand.preferredIntervals = interval
        register(center.skipBackwardCommand) { [weak self] event in
            let explicit = (event as? MPSkipIntervalCommandEvent)?.interval
            Task { @MainActor in
                guard let self else { return }
                self.onSkipBackward?(explicit ?? self.skipIntervalSeconds)
            }
            return .success
        }
        register(center.changePlaybackPositionCommand) { [weak self] event in
            guard let posEvent = event as? MPChangePlaybackPositionCommandEvent else {
                return .commandFailed
            }
            let pos = posEvent.positionTime
            Task { @MainActor in self?.onSeekAbsolute?(pos) }
            return .success
        }
        register(center.nextTrackCommand, enabled: false) { [weak self] _ in
            Task { @MainActor in self?.onNextTrack?() }
            return .success
        }
        register(center.previousTrackCommand, enabled: false) { [weak self] _ in
            Task { @MainActor in self?.onPreviousTrack?() }
            return .success
        }
        center.changePlaybackRateCommand.supportedPlaybackRates = [
            NSNumber(value: 0.5),
            NSNumber(value: 0.75),
            NSNumber(value: 1.0),
            NSNumber(value: 1.25),
            NSNumber(value: 1.5),
            NSNumber(value: 2.0),
        ]
        register(center.changePlaybackRateCommand) { [weak self] event in
            guard let rateEvent = event as? MPChangePlaybackRateCommandEvent else {
                return .commandFailed
            }
            let rate = Double(rateEvent.playbackRate)
            Task { @MainActor in self?.onChangePlaybackRate?(rate) }
            return .success
        }
    }

    public func updateNowPlaying(
        title: String,
        subtitle: String?,
        position: Double,
        duration: Double,
        rate: Double,
        paused: Bool,
        buffering: Bool = false,
        artworkURL: String? = nil,
        hasNextTrack: Bool = false,
        hasPreviousTrack: Bool = false,
        keepScreenAwake: Bool? = nil
    ) {
        isPlaying = !paused
        let safePosition = position.isFinite ? max(0, position) : 0
        let safeRate = rate.isFinite ? rate : 1.0
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: title,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: safePosition,
            MPNowPlayingInfoPropertyPlaybackRate: (paused || buffering) ? 0.0 : safeRate,
            MPNowPlayingInfoPropertyDefaultPlaybackRate: 1.0,
            MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.video.rawValue,
        ]
        if let subtitle, !subtitle.isEmpty {
            info[MPMediaItemPropertyAlbumTitle] = subtitle
        }
        if duration.isFinite, duration > 0 {
            info[MPMediaItemPropertyPlaybackDuration] = duration
        }
        if let artworkURL, !artworkURL.isEmpty {
            if cachedArtworkURL == artworkURL, let cachedArtwork {
                info[MPMediaItemPropertyArtwork] = cachedArtwork
            } else if cachedArtworkURL != artworkURL {
                loadArtwork(urlString: artworkURL)
            }
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = info
        if active {
            let center = MPRemoteCommandCenter.shared()
            center.nextTrackCommand.isEnabled = hasNextTrack
            center.previousTrackCommand.isEnabled = hasPreviousTrack
        }
        let disableIdle = keepScreenAwake ?? !paused
        UIApplication.shared.isIdleTimerDisabled = disableIdle
        cleanup.noteIdleTimerDisabled(disableIdle)
    }

    public func deactivate() {
        let wasActive = active
        active = false
        isPlaying = false
        wasPlayingBeforeInterruption = false

        cachedArtworkURL = nil
        cachedArtwork = nil
        if wasActive {
            cleanup.teardown(deactivateAudioSession: Self.deactivateAudioSessionAsync)
        } else {
            cleanup.setArtworkTask(nil)
            UIApplication.shared.isIdleTimerDisabled = false
        }
    }

    public func clearHandlers() {
        onPlay = nil
        onPause = nil
        onTogglePause = nil
        onSkipForward = nil
        onSkipBackward = nil
        onSeekAbsolute = nil
        onNextTrack = nil
        onPreviousTrack = nil
        onChangePlaybackRate = nil
        onMediaServicesReset = nil
        onAirPlayRouteChanged = nil
    }

    private func configureAudioSession() {
        Self.activateAudioSessionAsync()
    }

    private nonisolated static func activateAudioSessionAsync(completion: (@Sendable () -> Void)? = nil) {
        audioSessionQueue.async {
            let session = AVAudioSession.sharedInstance()
            #if os(iOS)
            try? session.setCategory(.playback, mode: .moviePlayback, policy: .longFormVideo, options: [])
            #else
            try? session.setCategory(.playback, mode: .moviePlayback, options: [])
            #endif
            try? session.setActive(true)
            if let completion {
                DispatchQueue.main.async(execute: completion)
            }
        }
    }

    private nonisolated static func deactivateAudioSessionAsync() {
        audioSessionQueue.async {
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
    }

    private func loadArtwork(urlString: String) {
        cachedArtworkURL = urlString
        cachedArtwork = nil
        let task = Task { [weak self] in
            guard let image = await ImagePipeline.shared.load(urlString: urlString, maxPixelSize: 512),
                  !Task.isCancelled,
                  let self,
                  self.active,
                  self.cachedArtworkURL == urlString
            else { return }
            let artwork = Self.makeArtwork(image: image)
            self.cachedArtwork = artwork
            var info = MPNowPlayingInfoCenter.default().nowPlayingInfo ?? [:]
            info[MPMediaItemPropertyArtwork] = artwork
            MPNowPlayingInfoCenter.default().nowPlayingInfo = info
        }
        cleanup.setArtworkTask(task)
    }

    /// Creates `MPMediaItemArtwork` outside `@MainActor` isolation so `MPNowPlayingInfoCenter`'s
    /// background serialization queue (`jpegDataWithSize:`) never hits a Swift 6 main-actor assertion.
    private nonisolated static func makeArtwork(image: UIImage) -> MPMediaItemArtwork {
        MPMediaItemArtwork(boundsSize: image.size) { _ in image }
    }

    /// Registers an `MPRemoteCommand` target outside `@MainActor` isolation so MediaPlayer can safely
    /// invoke the ObjC block from any internal queue without triggering a Swift 6 executor trap.
    private nonisolated static func addCommandTarget(
        _ command: MPRemoteCommand,
        handler: @escaping @Sendable (MPRemoteCommandEvent) -> MPRemoteCommandHandlerStatus
    ) -> Any {
        command.addTarget(handler: handler)
    }

    private func register(
        _ command: MPRemoteCommand,
        enabled: Bool = true,
        handler: @escaping @Sendable (MPRemoteCommandEvent) -> MPRemoteCommandHandlerStatus
    ) {
        command.isEnabled = enabled
        let token = Self.addCommandTarget(command, handler: handler)
        cleanup.appendCommandToken(command, token: token)
    }
}
