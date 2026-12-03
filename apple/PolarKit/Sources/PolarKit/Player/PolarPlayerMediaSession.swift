import AVFoundation
import Foundation
import MediaPlayer
import UIKit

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

    private var active = false
    private var isPlaying = false
    private var wasPlayingBeforeInterruption = false
    private var skipIntervalSeconds: Double = 10
    private var commandTokens: [(MPRemoteCommand, Any)] = []
    private var observers: [NSObjectProtocol] = []

    private var cachedArtworkURL: String?
    private var cachedArtwork: MPMediaItemArtwork?
    private var artworkTask: Task<Void, Never>?
    private nonisolated static let audioSessionQueue = DispatchQueue(label: "polarity.audio-session", qos: .userInitiated)

    public init() {}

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
        wasPlayingBeforeInterruption = false

        configureAudioSession()

        let session = AVAudioSession.sharedInstance()
        let nc = NotificationCenter.default
        let routeObs = nc.addObserver(
            forName: AVAudioSession.routeChangeNotification,
            object: session,
            queue: .main
        ) { [weak self] note in
            guard let reasonRaw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
                  let reason = AVAudioSession.RouteChangeReason(rawValue: reasonRaw),
                  reason == .oldDeviceUnavailable
            else { return }
            Task { @MainActor in
                self?.onPause?()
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
                    self.configureAudioSession()
                    let shouldResume = self.wasPlayingBeforeInterruption && opts.contains(.shouldResume)
                    self.wasPlayingBeforeInterruption = false
                    if shouldResume {
                        self.onPlay?()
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
            Task { @MainActor in
                self?.configureAudioSession()
            }
        }
        observers = [routeObs, interruptObs, resetObs]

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
            let secs = (event as? MPSkipIntervalCommandEvent)?.interval ?? 10
            Task { @MainActor in self?.onSkipForward?(secs) }
            return .success
        }
        center.skipBackwardCommand.preferredIntervals = interval
        register(center.skipBackwardCommand) { [weak self] event in
            let secs = (event as? MPSkipIntervalCommandEvent)?.interval ?? 10
            Task { @MainActor in self?.onSkipBackward?(secs) }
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
    }

    public func updateNowPlaying(
        title: String,
        subtitle: String?,
        position: Double,
        duration: Double,
        rate: Double,
        paused: Bool,
        artworkURL: String? = nil,
        hasNextTrack: Bool = false
    ) {
        isPlaying = !paused
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: title,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: max(0, position),
            MPNowPlayingInfoPropertyPlaybackRate: paused ? 0.0 : rate,
            MPNowPlayingInfoPropertyDefaultPlaybackRate: 1.0,
            MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.video.rawValue,
        ]
        if let subtitle, !subtitle.isEmpty {
            info[MPMediaItemPropertyAlbumTitle] = subtitle
        }
        if duration > 0 {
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
            MPRemoteCommandCenter.shared().nextTrackCommand.isEnabled = hasNextTrack
        }
        UIApplication.shared.isIdleTimerDisabled = !paused
    }

    public func deactivate() {
        guard active else { return }
        active = false
        isPlaying = false
        wasPlayingBeforeInterruption = false

        artworkTask?.cancel()
        artworkTask = nil
        cachedArtworkURL = nil
        cachedArtwork = nil

        UIApplication.shared.isIdleTimerDisabled = false
        for obs in observers {
            NotificationCenter.default.removeObserver(obs)
        }
        observers.removeAll()

        for (cmd, token) in commandTokens {
            cmd.removeTarget(token)
            cmd.isEnabled = false
        }
        commandTokens.removeAll()
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
        Self.deactivateAudioSessionAsync()
    }

    public func clearHandlers() {
        onPlay = nil
        onPause = nil
        onTogglePause = nil
        onSkipForward = nil
        onSkipBackward = nil
        onSeekAbsolute = nil
        onNextTrack = nil
    }

    private func configureAudioSession() {
        Self.activateAudioSessionAsync()
    }

    private nonisolated static func activateAudioSessionAsync() {
        audioSessionQueue.async {
            let session = AVAudioSession.sharedInstance()
            try? session.setCategory(.playback, mode: .moviePlayback, options: [])
            try? session.setActive(true)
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
        artworkTask?.cancel()
        artworkTask = Task { [weak self] in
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
        commandTokens.append((command, token))
    }
}
