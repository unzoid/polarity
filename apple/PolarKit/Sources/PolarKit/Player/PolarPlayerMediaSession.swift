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

    private var active = false
    private var commandTokens: [(MPRemoteCommand, Any)] = []
    private var observers: [NSObjectProtocol] = []

    public init() {}

    public func activate() {
        guard !active else { return }
        active = true

        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback, mode: .moviePlayback, options: [])
        try? session.setActive(true)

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
            switch type {
            case .began:
                Task { @MainActor in self?.onPause?() }
            case .ended:
                let optRaw = note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0
                let opts = AVAudioSession.InterruptionOptions(rawValue: optRaw)
                if opts.contains(.shouldResume) {
                    Task { @MainActor in self?.onPlay?() }
                }
            @unknown default:
                break
            }
        }
        observers = [routeObs, interruptObs]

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
        center.skipForwardCommand.preferredIntervals = [10]
        register(center.skipForwardCommand) { [weak self] event in
            let interval = (event as? MPSkipIntervalCommandEvent)?.interval ?? 10
            Task { @MainActor in self?.onSkipForward?(interval) }
            return .success
        }
        center.skipBackwardCommand.preferredIntervals = [10]
        register(center.skipBackwardCommand) { [weak self] event in
            let interval = (event as? MPSkipIntervalCommandEvent)?.interval ?? 10
            Task { @MainActor in self?.onSkipBackward?(interval) }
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
    }

    public func updateNowPlaying(
        title: String,
        subtitle: String?,
        position: Double,
        duration: Double,
        rate: Double,
        paused: Bool
    ) {
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: title,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: max(0, position),
            MPNowPlayingInfoPropertyPlaybackRate: paused ? 0.0 : rate,
        ]
        if let subtitle, !subtitle.isEmpty {
            info[MPMediaItemPropertyAlbumTitle] = subtitle
        }
        if duration > 0 {
            info[MPMediaItemPropertyPlaybackDuration] = duration
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = info
        UIApplication.shared.isIdleTimerDisabled = !paused
    }

    public func deactivate() {
        guard active else { return }
        active = false

        UIApplication.shared.isIdleTimerDisabled = false
        for obs in observers {
            NotificationCenter.default.removeObserver(obs)
        }
        observers.removeAll()

        for (cmd, token) in commandTokens {
            cmd.removeTarget(token)
        }
        commandTokens.removeAll()
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    private func register(
        _ command: MPRemoteCommand,
        handler: @escaping @Sendable (MPRemoteCommandEvent) -> MPRemoteCommandHandlerStatus
    ) {
        command.isEnabled = true
        let token = command.addTarget(handler: handler)
        commandTokens.append((command, token))
    }
}
