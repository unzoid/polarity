import AVFoundation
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
        Task { @MainActor in block(target) }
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

    func mpvEngineDidLoadFile(_ engine: PolarMpvEngine) {
        withOwner { $0.handleLoaded() }
    }

    func mpvEngineDidReachEOF(_ engine: PolarMpvEngine) {
        withOwner { $0.handleEOF() }
    }

    func mpvEngine(_ engine: PolarMpvEngine, didFailWithMessage message: String) {
        withOwner { $0.handleFailure(message) }
    }
}

/// Unified `@Observable` player controller driving `PolarMpvEngine` (LGPL `libmpv` loaded via `dlopen`)
/// with automatic `AVPlayer` fallback, Rust stream probing, skip segments, subtitle add-ons,
/// `crates/player::Tune` presets, Apple media session controls, and 5-second progress auto-save.
@Observable
@MainActor
public final class PolarPlayerController {
    public private(set) var engineKind: PlaybackEngineKind = .avPlayer
    public private(set) var position: Double = 0
    public private(set) var duration: Double = 0
    public private(set) var paused: Bool = false
    public private(set) var buffering: Bool = true
    public private(set) var loaded: Bool = false
    public private(set) var ended: Bool = false
    public private(set) var errorMessage: String?
    public private(set) var startupStage: String = "Preparing stream…"

    public private(set) var tracks: [PlaybackTrack] = []
    public private(set) var externalSubtitles: [SubtitleTrack] = []
    public private(set) var skipSegments: SkipSegments?
    public private(set) var activeSkip: SkipSegmentHit?
    public private(set) var upNextRemaining: Int?

    public var speed: Double = 1.0
    public var volume: Double = 100.0
    public var subtitleAppearance = SubtitleAppearance()
    public var tune = PlayerTuneState()
    /// What Settings asks of playback (set before `start`).
    public var preferences = PlayerPreferences()
    /// Segments already skipped by themselves this file (each once, so seeking back into one plays it).
    private var autoSkipped: Set<Double> = []
    /// The tracks were chosen by language for this file (once, so the user's own picks stand).
    private var tracksChosen = false

    public private(set) var activeRequest: PlaybackSessionRequest?
    public private(set) var videoSurfaceView: UIView

    private var mpvEngine: PolarMpvEngine?
    private let mpvProxy = MpvDelegateProxy()
    private var avPlayer: AVPlayer?
    private var avTimeObserver: Any?
    private var avEndObserver: NSObjectProtocol?
    private let avSurface = AVFallbackSurfaceView(frame: .zero)

    private weak var client: PolarClient?
    private let mediaSession = PolarPlayerMediaSession()
    private var saveTask: Task<Void, Never>?
    private var upNextTask: Task<Void, Never>?
    private var loadTask: Task<Void, Never>?
    private var closed = false

    public init(preferLibmpv: Bool = true, bundle: Bundle = .main) {
        self.videoSurfaceView = avSurface
        mpvProxy.attach(self)

        if preferLibmpv, let mpvPath = PolarMpvEngine.bundledLibmpvPath(in: bundle) {
            var opts: [String: String] = [:]
            for option in playerOptions() {
                opts[option.name] = option.value
            }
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

        wireMediaSession()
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
        upNextTask?.cancel()
        upNextTask = nil
        if fresh, abs(speed - preferences.startSpeed) > 0.001 {
            speed = preferences.startSpeed
        }
        self.client = client
        self.activeRequest = request
        self.closed = false
        self.errorMessage = nil
        self.ended = false
        self.loaded = false
        self.buffering = true
        self.position = startAt
        self.duration = 0
        self.tracks = []
        self.externalSubtitles = []
        self.skipSegments = nil
        self.activeSkip = nil
        self.upNextRemaining = nil
        self.startupStage = "Checking stream…"

        mediaSession.activate()
        updateNowPlaying()
        startProgressAutoSave()

        loadTask?.cancel()
        loadTask = Task { [weak self] in
            guard let self else { return }
            let isLocalFile = request.source.url.hasPrefix("file://") || request.source.url.hasPrefix("/")
            let finalURL: String
            if !isLocalFile, let client {
                do {
                    self.startupStage = "Probing source…"
                    finalURL = try await client.probeStream(
                        url: request.source.url,
                        headers: request.source.headers,
                        probeId: 1,
                        isUserLink: false
                    )
                } catch {
                    // Fall back to opening the original URL directly so libmpv/AVPlayer can still try.
                    finalURL = request.source.url
                }
            } else {
                finalURL = request.source.url
            }
            guard !Task.isCancelled, !self.closed else { return }

            self.startupStage = "Opening \(self.engineKind.rawValue)…"
            self.openStream(url: finalURL, headers: request.source.headers, startSeconds: startAt)
            self.applySubtitlePreferences()
            if abs(self.speed - 1) > 0.001 { self.setSpeed(self.speed) }

            // Hydrate skip segments & external subtitles in parallel without blocking playback.
            if !isLocalFile, let client {
                async let segsTask = try? client.skipSegments(videoId: request.videoId)
                async let subsTask = client.subtitles(kind: request.card.kind, videoId: request.videoId)
                let (segs, subs) = await (segsTask, subsTask)
                if !Task.isCancelled, !self.closed {
                    self.skipSegments = segs
                    self.externalSubtitles = subs
                    self.chooseExternalSubtitleIfNeeded()
                }
            }
        }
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
            episodes: current.episodes
        )
        start(request: updated, client: client)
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
                avPlayer.rate = Float(speed)
            }
            paused = shouldPause
            updateNowPlaying()
        }
        if shouldPause {
            saveProgressNow()
        }
    }

    public func seek(by seconds: Double) {
        let target = max(0, duration > 0 ? min(duration, position + seconds) : position + seconds)
        if let mpvEngine {
            mpvEngine.seekRelative(seconds)
            position = target
        } else if let avPlayer {
            let time = CMTime(seconds: target, preferredTimescale: 600)
            avPlayer.seek(to: time, toleranceBefore: .zero, toleranceAfter: .zero)
            position = target
        }
        refreshDynamicOverlays()
        updateNowPlaying()
    }

    public func seek(to seconds: Double) {
        let clamped = max(0, duration > 0 ? min(duration, seconds) : seconds)
        if let mpvEngine {
            mpvEngine.seekAbsolute(clamped)
            position = clamped
        } else if let avPlayer {
            let time = CMTime(seconds: clamped, preferredTimescale: 600)
            avPlayer.seek(to: time, toleranceBefore: .zero, toleranceAfter: .zero)
            position = clamped
        }
        refreshDynamicOverlays()
        updateNowPlaying()
    }

    public func setSpeed(_ newSpeed: Double) {
        let clamped = min(max(newSpeed, 0.5), 2.5)
        speed = clamped
        if let mpvEngine {
            mpvEngine.setSpeed(clamped)
        } else if let avPlayer, !paused {
            avPlayer.rate = Float(clamped)
        }
        updateNowPlaying()
    }

    public func setVolume(_ newVolume: Double) {
        let clamped = min(max(newVolume, 0), 150)
        volume = clamped
        if let mpvEngine {
            mpvEngine.setVolume(clamped)
        } else if let avPlayer {
            avPlayer.volume = Float(min(clamped / 100.0, 1.0))
        }
    }

    public func selectAudioTrack(_ track: PlaybackTrack?) {
        mpvEngine?.selectAudioTrack(track?.id ?? 0)
    }

    public func selectSubtitleTrack(_ track: PlaybackTrack?) {
        mpvEngine?.selectSubtitleTrack(track?.id ?? 0)
    }

    public func selectExternalSubtitle(_ sub: SubtitleTrack) {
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
        tune = next
        if let mpvEngine {
            for opt in tuneOptions(tune: next.asRustTune(audioChannels: 2)) {
                mpvEngine.setProperty(opt.name, value: opt.value)
            }
            mpvEngine.setVideoZoom(next.zoomFill ? 0.14 : 0.0)
        } else {
            avSurface.playerLayer.videoGravity = next.zoomFill ? .resizeAspectFill : .resizeAspect
        }
    }

    public func skipActiveSegment() {
        guard let hit = activeSkip else { return }
        seek(to: hit.endSeconds)
        activeSkip = nil
    }

    public func cancelUpNext() {
        upNextTask?.cancel()
        upNextTask = nil
        upNextRemaining = nil
    }

    public func saveProgressNow() {
        guard let client, let req = activeRequest, duration > 30, position > 5 else { return }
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
        closed = true
        saveProgressNow()
        loadTask?.cancel()
        saveTask?.cancel()
        upNextTask?.cancel()

        if let mpvEngine {
            mpvEngine.close()
            self.mpvEngine = nil
        }
        teardownAVPlayer()
        mediaSession.deactivate()
    }

    // MARK: Engine Setup & Events

    private func openStream(url: String, headers: [Header], startSeconds: Double) {
        if let mpvEngine {
            let fields = headerFields(headers: headers)
            mpvEngine.loadURL(url, headers: fields, startSeconds: startSeconds)
            applyTune(tune)
            applySubtitleAppearance(subtitleAppearance)
        } else {
            openAVPlayer(url: url, headers: headers, startSeconds: startSeconds)
        }
    }

    private func openAVPlayer(url: String, headers: [Header], startSeconds: Double) {
        teardownAVPlayer()
        guard let parsed = URL(string: url) else {
            errorMessage = "Invalid stream URL"
            buffering = false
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

        if startSeconds > 0.5 {
            player.seek(to: CMTime(seconds: startSeconds, preferredTimescale: 600))
        }
        player.play()
        paused = false

        let interval = CMTime(seconds: 0.5, preferredTimescale: 600)
        avTimeObserver = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { [weak self] time in
            Task { @MainActor in
                guard let self, let currentItem = self.avPlayer?.currentItem else { return }
                if currentItem.status == .failed {
                    self.handleFailure(currentItem.error?.localizedDescription ?? "AVPlayer failed to open stream")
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
                self.handleBuffering(currentItem.isPlaybackBufferEmpty && !currentItem.isPlaybackLikelyToKeepUp)
            }
        }
        avEndObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemDidPlayToEndTime,
            object: item,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.handleEOF()
            }
        }
    }

    private func teardownAVPlayer() {
        if let obs = avTimeObserver, let player = avPlayer {
            player.removeTimeObserver(obs)
        }
        avTimeObserver = nil
        if let endObs = avEndObserver {
            NotificationCenter.default.removeObserver(endObs)
        }
        avEndObserver = nil
        avPlayer?.pause()
        avPlayer = nil
        avSurface.playerLayer.player = nil
    }

    private func wireMediaSession() {
        mediaSession.onPlay = { [weak self] in self?.setPaused(false) }
        mediaSession.onPause = { [weak self] in self?.setPaused(true) }
        mediaSession.onTogglePause = { [weak self] in self?.togglePause() }
        mediaSession.onSkipForward = { [weak self] secs in self?.seek(by: secs) }
        mediaSession.onSkipBackward = { [weak self] secs in self?.seek(by: -secs) }
        mediaSession.onSeekAbsolute = { [weak self] pos in self?.seek(to: pos) }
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
            rate: speed,
            paused: paused
        )
    }

    private func refreshDynamicOverlays() {
        activeSkip = SkipSegmentHit.active(at: position, in: skipSegments)
        if let hit = activeSkip, !autoSkipped.contains(hit.startSeconds) {
            let wanted = hit.kind == .intro ? preferences.autoSkipIntro : preferences.autoSkipRecap
            if wanted {
                autoSkipped.insert(hit.startSeconds)
                seek(to: hit.endSeconds)
                return
            }
        }
        if preferences.autoplayNext, preferences.nextUpAtCredits, activeRequest?.nextEpisode != nil, upNextRemaining == nil {
            let nearOutro = skipSegments?.outro.map { position >= $0.start } ?? false
            let nearEnd = duration > 120 && (duration - position) <= 15
            if nearOutro || nearEnd {
                startUpNextCountdown()
            }
        }
    }

    private func startUpNextCountdown() {
        guard upNextTask == nil, preferences.autoplayNext else { return }
        let from = max(3, preferences.countdownSeconds)
        upNextRemaining = from
        upNextTask = Task { [weak self] in
            for remaining in stride(from: from, through: 0, by: -1) {
                guard let self, !Task.isCancelled else { return }
                self.upNextRemaining = remaining
                if remaining > 0 {
                    try? await Task.sleep(for: .seconds(1))
                }
            }
        }
    }

    fileprivate func handlePosition(_ value: Double) {
        position = value
        refreshDynamicOverlays()
    }

    fileprivate func handleDuration(_ value: Double) {
        duration = value
        updateNowPlaying()
    }

    fileprivate func handlePaused(_ value: Bool) {
        paused = value
        updateNowPlaying()
    }

    fileprivate func handleBuffering(_ value: Bool) {
        buffering = value
    }

    fileprivate func handleTrackListJSON(_ json: String) {
        tracks = PlaybackTrack.parseMpvTrackList(json: json)
        chooseTracksIfNeeded()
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

        let subs = tracks.filter { $0.kind == "sub" }
        let wantSubs = !p.subtitleLanguage.isEmpty && !(p.subtitlesForeignOnly && audioLang == p.subtitleLanguage)
        if !wantSubs {
            mpvEngine.selectSubtitleTrack(0)
        } else if let match = subs.first(where: { PlayerPreferences.base($0.lang) == p.subtitleLanguage }) {
            mpvEngine.selectSubtitleTrack(match.id)
        } else {
            mpvEngine.selectSubtitleTrack(0)
            chooseExternalSubtitleIfNeeded()
        }
    }

    /// No embedded subtitle in the wanted language: one from an add-on, when one has it.
    private func chooseExternalSubtitleIfNeeded() {
        let p = preferences
        guard tracksChosen, !p.subtitleLanguage.isEmpty, let mpvEngine else { return }
        let subs = tracks.filter { $0.kind == "sub" }
        if subs.contains(where: { PlayerPreferences.base($0.lang) == p.subtitleLanguage }) { return }
        let audioLang = PlayerPreferences.base(tracks.first { $0.kind == "audio" && $0.selected }?.lang)
        if p.subtitlesForeignOnly && audioLang == p.subtitleLanguage { return }
        if let ext = externalSubtitles.first(where: { PlayerPreferences.base($0.lang) == p.subtitleLanguage }) {
            mpvEngine.addSubtitleURL(ext.url)
        }
    }

    /// The subtitle look from Settings → Subtitles & Audio: size and lift (as the player's own Size and
    /// Position start from), colour and opacity, outline or shadow, a background box, the font, and whether
    /// styled (ASS/SSA) subtitles keep their own.
    /// A changed subtitle style, applied at once (Subtitle Style in the player); the delay set for this video
    /// stays.
    public func applySubtitleStyle(from next: PlayerPreferences) {
        let delay = subtitleAppearance.delaySeconds
        preferences = next
        applySubtitlePreferences()
        if delay != 0 {
            var kept = subtitleAppearance
            kept.delaySeconds = delay
            applySubtitleAppearance(kept)
        }
    }

    private func applySubtitlePreferences() {
        let p = preferences
        subtitleAppearance = SubtitleAppearance(
            scale: Double(min(max(p.subtitleSize, 60), 180)) / 100,
            delaySeconds: 0,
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
        // As the other apps (SubtitleSettings.tsx): outline widths per choice, a shadow unless the line is bare.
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
        loaded = true
        buffering = false
        startupStage = ""
        updateNowPlaying()
    }

    fileprivate func handleEOF() {
        ended = true
        buffering = false
        saveProgressNow()
        if activeRequest?.nextEpisode != nil, preferences.autoplayNext {
            startUpNextCountdown()
        }
    }

    fileprivate func handleFailure(_ message: String) {
        errorMessage = message
        buffering = false
    }
}
