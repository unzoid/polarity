import Foundation
import PolarFFI

public enum PlaybackEngineKind: String, Sendable, Equatable {
    case libmpv = "libmpv"
    case avPlayer = "AVPlayer"
}

/// Embedded audio or subtitle track reported by mpv's `track-list` or AVPlayer media selection.
public struct PlaybackTrack: Identifiable, Hashable, Sendable {
    public let id: Int
    /// `"audio"` or `"sub"`.
    public let kind: String
    public let label: String
    public let title: String?
    public let lang: String?
    public let selected: Bool
    public let codec: String?
    public let channels: Int?
    public let isForced: Bool
    public let isHearingImpaired: Bool
    public let isExternal: Bool
    public let externalFilename: String?

    public init(
        id: Int,
        kind: String,
        label: String,
        title: String? = nil,
        lang: String? = nil,
        selected: Bool,
        codec: String? = nil,
        channels: Int? = nil,
        isForced: Bool = false,
        isHearingImpaired: Bool = false,
        isExternal: Bool = false,
        externalFilename: String? = nil
    ) {
        self.id = id
        self.kind = kind
        self.label = label
        self.title = title
        self.lang = lang
        self.selected = selected
        self.codec = codec
        self.channels = channels
        self.isForced = isForced
        self.isHearingImpaired = isHearingImpaired
        self.isExternal = isExternal
        self.externalFilename = externalFilename
    }

    /// User-facing track label formatting ISO language codes via `PolarL10n.shared.languageDisplayName(for:)`.
    @MainActor
    public var localizedLabel: String {
        if title != nil || codec != nil {
            var parts: [String] = []
            if let title, !title.isEmpty {
                parts.append(title)
            }
            if let lang, !lang.isEmpty {
                let display = PolarL10n.shared.languageDisplayName(for: lang)
                parts.append(display.isEmpty ? lang.uppercased() : display)
            }
            if let codec, !codec.isEmpty {
                parts.append(codec)
            }
            if !parts.isEmpty {
                return parts.joined(separator: " · ")
            }
        } else if let lang, !lang.isEmpty {
            let display = PolarL10n.shared.languageDisplayName(for: lang)
            if !display.isEmpty, label.isEmpty || label.caseInsensitiveCompare(lang) == .orderedSame {
                return display
            }
        }
        if !label.isEmpty {
            return label
        }
        return PolarL10n.format("apple_player.trackNumber", defaultValue: "Track %1$lld", Int64(id))
    }

    public var channelBadge: String? {
        guard let channels, channels > 0 else { return nil }
        switch channels {
        case 1: return PolarL10n.string("apple_player.channelMono", defaultValue: "Mono")
        case 2: return PolarL10n.string("apple_player.channelStereo", defaultValue: "Stereo")
        case 6: return "5.1"
        case 8: return "7.1"
        default: return PolarL10n.format("apple_player.channelCountShort", defaultValue: "%1$lldch", Int64(channels))
        }
    }

    public var detailBadges: [String] {
        var out: [String] = []
        if let ch = channelBadge { out.append(ch) }
        if isForced { out.append(PolarL10n.string("apple_player.trackForced", defaultValue: "Forced")) }
        if isHearingImpaired { out.append("SDH") }
        if isExternal { out.append(PolarL10n.string("apple_player.trackExternal", defaultValue: "External")) }
        return out
    }

    public static func parseMpvTrackList(json: String) -> [PlaybackTrack] {
        guard let data = json.data(using: .utf8),
              let list = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]]
        else { return [] }

        return list.compactMap { item in
            guard let kind = item["type"] as? String, kind == "audio" || kind == "sub",
                  let idNum = item["id"] as? NSNumber
            else { return nil }

            let id = idNum.intValue
            let lang = (item["lang"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            let codec = (item["codec"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            let channels = (item["demux-channel-count"] as? NSNumber)?.intValue
            let isForced = (item["forced"] as? Bool) ?? false
            let isHearingImpaired = (item["hearing-impaired"] as? Bool) ?? false
            let isExternal = (item["external"] as? Bool) ?? false
            let externalFilename = (item["external-filename"] as? String).flatMap { $0.isEmpty ? nil : $0 }

            let title = (item["title"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            var parts: [String] = []
            if let title { parts.append(title) }
            if let lang { parts.append(lang.uppercased()) }
            if let codec { parts.append(codec) }
            let label = parts.isEmpty
                ? PolarL10n.format("apple_player.trackNumber", defaultValue: "Track %1$lld", Int64(id))
                : parts.joined(separator: " · ")
            return PlaybackTrack(
                id: id,
                kind: kind,
                label: label,
                title: title,
                lang: lang,
                selected: (item["selected"] as? Bool) ?? false,
                codec: codec,
                channels: channels,
                isForced: isForced,
                isHearingImpaired: isHearingImpaired,
                isExternal: isExternal,
                externalFilename: externalFilename
            )
        }
    }
}

/// Container chapter reported by mpv's `chapter-list`.
public struct PlaybackChapter: Identifiable, Hashable, Sendable {
    public let id: Int
    public let title: String
    public let time: Double

    public init(id: Int, title: String, time: Double) {
        self.id = id
        self.title = title
        self.time = time
    }

    public static func parseMpvChapterList(json: String) -> [PlaybackChapter] {
        guard let data = json.data(using: .utf8),
              let list = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]]
        else { return [] }

        return list.enumerated().compactMap { index, item in
            guard let timeNum = item["time"] as? NSNumber else { return nil }
            let t = timeNum.doubleValue
            guard t.isFinite, t >= 0 else { return nil }
            let title = (item["title"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return PlaybackChapter(id: index, title: title, time: t)
        }
        .sorted { $0.time < $1.time }
    }

    public static func title(at position: Double, in chapters: [PlaybackChapter]) -> String? {
        var active: PlaybackChapter?
        for chapter in chapters {
            if chapter.time <= position {
                active = chapter
            } else {
                break
            }
        }
        guard let title = active?.title, !title.isEmpty else { return nil }
        return title
    }

    /// Derives intro / recap / outro spans from standard chapter names (matching `SkipSegments.tsx`).
    public static func deriveSkipSegments(from chapters: [PlaybackChapter], duration: Double) -> SkipSegments? {
        guard !chapters.isEmpty else { return nil }
        var opening: SkipSpan?
        var intro: SkipSpan?
        var recap: SkipSpan?
        var outro: SkipSpan?

        for (idx, chapter) in chapters.enumerated() {
            let cleaned = chapter.title
                .trimmingCharacters(in: .whitespacesAndNewlines)
                .replacingOccurrences(of: #"^\d+[.)\s-]+"#, with: "", options: .regularExpression)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !cleaned.isEmpty else { continue }
            let end: Double
            if idx + 1 < chapters.count {
                end = chapters[idx + 1].time
            } else if duration.isFinite, duration > chapter.time {
                end = duration
            } else {
                continue
            }
            guard end > chapter.time else { continue }
            let span = SkipSpan(start: chapter.time, end: end)
            if cleaned.range(of: #"^(opening(\s+(credits|sequence|titles?))?|op\d*|title sequence|main titles?)$"#, options: [.regularExpression, .caseInsensitive]) != nil {
                if opening == nil { opening = span }
            } else if cleaned.range(of: #"^intro(duction)?$"#, options: [.regularExpression, .caseInsensitive]) != nil {
                if intro == nil { intro = span }
            } else if cleaned.range(of: #"^(recap|previously(\s+on)?\b.*)$"#, options: [.regularExpression, .caseInsensitive]) != nil {
                if recap == nil { recap = span }
            } else if cleaned.range(of: #"^(outro|ending(\s+credits)?|ed\d*|end credits|closing credits|credits)$"#, options: [.regularExpression, .caseInsensitive]) != nil {
                if outro == nil { outro = span }
            }
        }

        let resolvedIntro = opening ?? intro
        guard resolvedIntro != nil || recap != nil || outro != nil else { return nil }
        return SkipSegments(intro: resolvedIntro, recap: recap, outro: outro, postCredits: nil)
    }

    /// Merges chapter-derived segments with online IntroDB/AniSkip segments (file chapters win when present).
    public static func mergeSkipSegments(online: SkipSegments?, chapters: SkipSegments?) -> SkipSegments? {
        guard let chapters else { return online }
        guard let online else { return chapters }
        return SkipSegments(
            intro: chapters.intro ?? online.intro,
            recap: chapters.recap ?? online.recap,
            outro: chapters.outro ?? online.outro,
            postCredits: online.postCredits
        )
    }
}

/// Video framing / aspect ratio presets mapped to libmpv and AVPlayerLayer.
public enum VideoAspectMode: String, CaseIterable, Identifiable, Codable, Sendable {
    case auto = "auto"
    case fit = "fit"
    case fill = "fill"
    case ratio16x9 = "16:9"
    case ratio4x3 = "4:3"
    case ratio21x9 = "21:9"
    case stretch = "stretch"

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .auto: return PolarL10n.string("apple_player.auto", defaultValue: "Auto")
        case .fit: return PolarL10n.string("apple_player.aspectFit", defaultValue: "Fit")
        case .fill: return PolarL10n.string("apple_player.aspectFill", defaultValue: "Fill")
        case .ratio16x9: return "16:9"
        case .ratio4x3: return "4:3"
        case .ratio21x9: return "21:9"
        case .stretch: return PolarL10n.string("apple_player.aspectStretch", defaultValue: "Stretch")
        }
    }
}

/// HDR output / tone-mapping preset (mirrors `crates/player/src/tune.rs::HdrOutput`).
public enum VideoHdrMode: String, CaseIterable, Identifiable, Codable, Sendable {
    case auto = "auto"
    case hdr = "hdr"
    case sdr = "sdr"

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .auto: return PolarL10n.string("apple_player.auto", defaultValue: "Auto")
        case .hdr: return "HDR"
        case .sdr: return PolarL10n.string("apple_player.hdrToneMapSdr", defaultValue: "Tone-Map SDR")
        }
    }
}

/// Live subtitle appearance controls applied directly to mpv properties.
public struct SubtitleAppearance: Equatable, Sendable {
    /// Multiplier (`0.5` ... `2.0`).
    public var scale: Double = 1.0
    /// Offset in seconds (`-30.0` ... `+30.0`).
    public var delaySeconds: Double = 0.0
    /// Vertical position percent from top (`60` ... `100`).
    public var verticalPosition: Int = 95

    public init(scale: Double = 1.0, delaySeconds: Double = 0.0, verticalPosition: Int = 95) {
        self.scale = scale
        self.delaySeconds = delaySeconds
        self.verticalPosition = verticalPosition
    }
}

/// Read-ahead buffer size preset (mirrors `crates/player/src/tune.rs::BufferSize` on iOS).
public enum PlayerBufferPreset: String, CaseIterable, Identifiable, Codable, Sendable {
    case small = "small"
    case normal = "normal"
    case large = "large"

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .small: return PolarL10n.string("apple_player.bufferSmall", defaultValue: "Small")
        case .normal: return PolarL10n.string("apple_player.bufferNormal", defaultValue: "Normal")
        case .large: return PolarL10n.string("apple_player.bufferLarge", defaultValue: "Large")
        }
    }

    /// Seconds ahead for mpv's `demuxer-readahead-secs` / `cache-secs`.
    public var readAheadSeconds: Int {
        switch self {
        case .small: return 30
        case .normal: return 90
        case .large: return 300
        }
    }

    /// Max bytes for mpv's `demuxer-max-bytes` on mobile memory budgets (`crates/player/src/tune.rs`).
    public var maxBytes: String {
        switch self {
        case .small: return "32MiB"
        case .normal: return "64MiB"
        case .large: return "128MiB"
        }
    }
}

/// User-facing picture & sound tuning options mapped to `crates/player::Tune` via UniFFI.
public struct PlayerTuneState: Equatable, Sendable {
    public var dialogueBoost: Bool = false
    public var volumeLeveling: Bool = false
    public var drcProfile: PlayerDrcProfile = .livingRoom
    public var deband: PlayerDebandMode = .off
    public var hwdec: Bool = true
    public var zoomFill: Bool = false
    public var aspectMode: VideoAspectMode = .auto
    public var deinterlace: Bool = false
    public var hdrMode: VideoHdrMode = .auto
    public var bufferPreset: PlayerBufferPreset = .normal
    public var audioDelaySeconds: Double = 0.0

    public init(
        dialogueBoost: Bool = false,
        volumeLeveling: Bool = false,
        drcProfile: PlayerDrcProfile = .livingRoom,
        deband: PlayerDebandMode = .off,
        hwdec: Bool = true,
        zoomFill: Bool = false,
        aspectMode: VideoAspectMode = .auto,
        deinterlace: Bool = false,
        hdrMode: VideoHdrMode = .auto,
        bufferPreset: PlayerBufferPreset = .normal,
        audioDelaySeconds: Double = 0.0
    ) {
        self.dialogueBoost = dialogueBoost
        self.volumeLeveling = volumeLeveling
        self.drcProfile = drcProfile
        self.deband = deband
        self.hwdec = hwdec
        self.zoomFill = zoomFill
        self.aspectMode = zoomFill && aspectMode == .auto ? .fill : aspectMode
        self.deinterlace = deinterlace
        self.hdrMode = hdrMode
        self.bufferPreset = bufferPreset
        self.audioDelaySeconds = audioDelaySeconds
    }

    public func asRustTune(audioChannels: UInt8 = 2) -> PlayerTune {
        PlayerTune(
            dialogueBoost: dialogueBoost,
            volumeLeveling: volumeLeveling,
            drcProfile: drcProfile,
            deband: deband,
            hwdec: hwdec,
            audioChannels: audioChannels
        )
    }

    private static let defaultsKey = "polarity.player.tune.v1"

    /// Reads synchronized Settings (`polarity.prefs.*`) and player-local (`polarity.player.tune.v1`) tuning defaults.
    public static func loadSaved(from defaults: UserDefaults = .standard) -> PlayerTuneState {
        let dict = defaults.dictionary(forKey: defaultsKey) ?? [:]

        let dialogueBoost = (defaults.object(forKey: "polarity.prefs.dialogueBoost") as? Bool)
            ?? (dict["dialogueBoost"] as? Bool)
            ?? false
        let volumeLeveling = (defaults.object(forKey: "polarity.prefs.volumeLeveling") as? Bool)
            ?? (dict["volumeLeveling"] as? Bool)
            ?? false
        let drcRaw = defaults.string(forKey: "polarity.prefs.drcProfile") ?? (dict["drcProfile"] as? String)
        let drc: PlayerDrcProfile = switch drcRaw {
        case "pure": .pure
        case "lateNight": .lateNight
        default: .livingRoom
        }
        let debandRaw = defaults.string(forKey: "polarity.prefs.deband") ?? (dict["deband"] as? String)
        let deband: PlayerDebandMode = switch debandRaw {
        case "auto": .auto
        case "on": .on
        default: .off
        }
        let hwdec = (defaults.object(forKey: "polarity.prefs.hwdec") as? Bool)
            ?? (dict["hwdec"] as? Bool)
            ?? true
        let hdrRaw = defaults.string(forKey: "polarity.prefs.hdrOutput") ?? (dict["hdrMode"] as? String)
        let hdr: VideoHdrMode = switch hdrRaw {
        case "screen", "hdr": .hdr
        case "sdr": .sdr
        default: .auto
        }
        let bufferRaw = defaults.string(forKey: "polarity.prefs.buffer") ?? (dict["bufferPreset"] as? String)
        let buffer = bufferRaw.flatMap(PlayerBufferPreset.init(rawValue:)) ?? .normal
        let aspect = (dict["aspectMode"] as? String).flatMap(VideoAspectMode.init(rawValue:)) ?? .auto
        let deinterlace = dict["deinterlace"] as? Bool ?? false

        return PlayerTuneState(
            dialogueBoost: dialogueBoost,
            volumeLeveling: volumeLeveling,
            drcProfile: drc,
            deband: deband,
            hwdec: hwdec,
            zoomFill: aspect == .fill,
            aspectMode: aspect,
            deinterlace: deinterlace,
            hdrMode: hdr,
            bufferPreset: buffer,
            audioDelaySeconds: 0.0
        )
    }

    /// Saves tuning state to both `polarity.player.tune.v1` and the shared Settings `polarity.prefs.*` keys.
    public func save(to defaults: UserDefaults = .standard) {
        let drcStr: String = switch drcProfile {
        case .pure: "pure"
        case .livingRoom: "livingRoom"
        case .lateNight: "lateNight"
        }
        let debandStr: String = switch deband {
        case .off: "off"
        case .auto: "auto"
        case .on: "on"
        }
        let settingsHdrStr: String = switch hdrMode {
        case .auto: "auto"
        case .hdr: "screen"
        case .sdr: "sdr"
        }
        let dict: [String: Any] = [
            "dialogueBoost": dialogueBoost,
            "volumeLeveling": volumeLeveling,
            "drcProfile": drcStr,
            "deband": debandStr,
            "hwdec": hwdec,
            "aspectMode": aspectMode.rawValue,
            "deinterlace": deinterlace,
            "hdrMode": hdrMode.rawValue,
            "bufferPreset": bufferPreset.rawValue,
        ]
        defaults.set(dict, forKey: Self.defaultsKey)
        defaults.set(dialogueBoost, forKey: "polarity.prefs.dialogueBoost")
        defaults.set(volumeLeveling, forKey: "polarity.prefs.volumeLeveling")
        defaults.set(drcStr, forKey: "polarity.prefs.drcProfile")
        defaults.set(debandStr, forKey: "polarity.prefs.deband")
        defaults.set(hwdec, forKey: "polarity.prefs.hwdec")
        defaults.set(settingsHdrStr, forKey: "polarity.prefs.hdrOutput")
        defaults.set(bufferPreset.rawValue, forKey: "polarity.prefs.buffer")
    }
}

/// Active skip segment (intro / recap / credits / post-credits) matching the current playhead.
public struct SkipSegmentHit: Equatable, Sendable {
    public enum Kind: String, Sendable {
        case intro = "Skip Intro"
        case recap = "Skip Recap"
        case credits = "Skip Credits"
        case postCredits = "Skip to Post-Credits"

        public var localizedLabel: String {
            switch self {
            case .intro: return L10n.Player.skipIntro
            case .recap: return L10n.Player.skipRecap
            case .credits: return PolarL10n.string("apple_player.skipCredits", defaultValue: "Skip Credits")
            case .postCredits: return PolarL10n.string("apple_player.skipPostCredits", defaultValue: "Skip to Post-Credits")
            }
        }
    }

    public let kind: Kind
    public let startSeconds: Double
    public let endSeconds: Double

    public static func active(
        at position: Double,
        in segments: SkipSegments?,
        includeCredits: Bool = false
    ) -> SkipSegmentHit? {
        guard let segments else { return nil }
        if let recap = segments.recap, position >= recap.start, position < recap.end - 1.0 {
            return SkipSegmentHit(kind: .recap, startSeconds: recap.start, endSeconds: recap.end)
        }
        if let intro = segments.intro, position >= intro.start, position < intro.end - 1.0 {
            return SkipSegmentHit(kind: .intro, startSeconds: intro.start, endSeconds: intro.end)
        }
        if let outro = segments.outro, position >= outro.start, position < outro.end - 1.0 {
            if let post = segments.postCredits {
                if post.start > position + 1.0 {
                    return SkipSegmentHit(kind: .postCredits, startSeconds: outro.start, endSeconds: post.start)
                }
                if position >= post.start && position < post.end {
                    return nil
                }
            }
            if includeCredits {
                return SkipSegmentHit(kind: .credits, startSeconds: outro.start, endSeconds: outro.end)
            }
        }
        return nil
    }
}

/// On-demand technical playback telemetry for the Stats-for-Nerds HUD (all URLs/tokens excluded).
public struct PlayerStatsSnapshot: Equatable, Sendable {
    public let engine: PlaybackEngineKind
    public let container: String?
    public let videoCodec: String?
    public let resolution: String?
    public let fps: String?
    public let pixelFormat: String?
    public let colorSpace: String?
    public let hwdec: String?
    public let videoBitrateKbps: Int?
    public let audioCodec: String?
    public let audioChannels: String?
    public let audioSampleRateHz: Int?
    public let audioBitrateKbps: Int?
    public let cacheSeconds: Double?
    public let droppedFrames: Int
    public let decoderDroppedFrames: Int
    public let avSyncMs: Double?
    public let speed: Double
    public let sourceLabel: String?
    public let isExternalPlayback: Bool
    public let isPiP: Bool

    public init(
        engine: PlaybackEngineKind,
        container: String? = nil,
        videoCodec: String? = nil,
        resolution: String? = nil,
        fps: String? = nil,
        pixelFormat: String? = nil,
        colorSpace: String? = nil,
        hwdec: String? = nil,
        videoBitrateKbps: Int? = nil,
        audioCodec: String? = nil,
        audioChannels: String? = nil,
        audioSampleRateHz: Int? = nil,
        audioBitrateKbps: Int? = nil,
        cacheSeconds: Double? = nil,
        droppedFrames: Int = 0,
        decoderDroppedFrames: Int = 0,
        avSyncMs: Double? = nil,
        speed: Double = 1.0,
        sourceLabel: String? = nil,
        isExternalPlayback: Bool = false,
        isPiP: Bool = false
    ) {
        self.engine = engine
        self.container = container
        self.videoCodec = videoCodec
        self.resolution = resolution
        self.fps = fps
        self.pixelFormat = pixelFormat
        self.colorSpace = colorSpace
        self.hwdec = hwdec
        self.videoBitrateKbps = videoBitrateKbps
        self.audioCodec = audioCodec
        self.audioChannels = audioChannels
        self.audioSampleRateHz = audioSampleRateHz
        self.audioBitrateKbps = audioBitrateKbps
        self.cacheSeconds = cacheSeconds
        self.droppedFrames = droppedFrames
        self.decoderDroppedFrames = decoderDroppedFrames
        self.avSyncMs = avSyncMs
        self.speed = speed
        self.sourceLabel = sourceLabel
        self.isExternalPlayback = isExternalPlayback
        self.isPiP = isPiP
    }

    /// Formats `audioSampleRateHz` cleanly without integer truncation (e.g. `44100` → `"44.1 kHz"`, `48000` → `"48 kHz"`).
    public var formattedAudioSampleRate: String? {
        guard let hz = audioSampleRateHz, hz > 0 else { return nil }
        return Self.formatSampleRate(hz)
    }

    public static func formatSampleRate(_ hz: Int) -> String {
        guard hz > 0 else { return "0 Hz" }
        if hz < 1000 {
            return "\(hz) Hz"
        }
        if hz % 1000 == 0 {
            return "\(hz / 1000) kHz"
        }
        if hz % 100 == 0 {
            return String(format: "%.1f kHz", Double(hz) / 1000.0)
        }
        return String(format: "%.2f kHz", Double(hz) / 1000.0)
    }
}

/// Sleep timer choices (mirrors `src/lib/playback/sleepTimer.ts`).
public enum SleepTimerChoice: String, CaseIterable, Identifiable, Sendable {
    case off
    case minutes15
    case minutes30
    case minutes45
    case minutes60
    case endOfEpisode

    public var id: String { rawValue }

    public var label: String {
        label(isSeries: true)
    }

    public func label(isSeries: Bool) -> String {
        switch self {
        case .off: return L10n.Common.off
        case .minutes15: return L10n.Media.runtimeMinutes(minutes: 15)
        case .minutes30: return L10n.Media.runtimeMinutes(minutes: 30)
        case .minutes45: return L10n.Media.runtimeMinutes(minutes: 45)
        case .minutes60: return L10n.Media.runtimeMinutes(minutes: 60)
        case .endOfEpisode:
            return isSeries
                ? PolarL10n.string("apple_player.sleepEndOfEpisode", defaultValue: "End of Episode")
                : PolarL10n.string("apple_player.sleepEndOfVideo", defaultValue: "End of Video")
        }
    }

    public var durationSeconds: Double? {
        switch self {
        case .off, .endOfEpisode: return nil
        case .minutes15: return 15 * 60
        case .minutes30: return 30 * 60
        case .minutes45: return 45 * 60
        case .minutes60: return 60 * 60
        }
    }
}

/// Binary-search cue lookup for Seekr preview sprite sheets (`Scrubber.tsx:nearestCue`).
public enum SeekPreviewLookup {
    public static func nearestCue(in track: SeekPreviewTrack, at seconds: Double, duration: Double) -> SeekCue? {
        guard !track.cues.isEmpty, duration > 0 else { return nil }
        let durationMs = duration * 1000.0
        let offset = track.sourceDurationMs > 0 ? (Double(track.sourceDurationMs) - durationMs) : 0
        let targetMs = max(0, seconds * 1000.0 + offset)

        var lo = 0
        var hi = track.cues.count - 1
        while lo < hi {
            let mid = (lo + hi + 1) >> 1
            if Double(track.cues[mid].startMs) <= targetMs {
                lo = mid
            } else {
                hi = mid - 1
            }
        }
        let cue = track.cues[lo]
        if lo + 1 < track.cues.count {
            let next = track.cues[lo + 1]
            if targetMs - Double(cue.startMs) > Double(cue.endMs) - targetMs {
                return next
            }
        }
        return cue
    }
}

/// Everything needed to open `PlayerView` for a movie or episode.
public struct PlaybackSessionRequest: Identifiable, Hashable, Sendable {
    public let id: String
    public let card: Card
    public let videoId: String
    public let subtitle: String?
    public let season: UInt32?
    public let episode: UInt32?
    public let episodeTitle: String?
    public let source: Source
    public let resumeAt: Double
    public let episodes: [Episode]
    public let isAnime: Bool
    /// Ranked auto-pick candidates (including `source`) for automatic failover when a source fails probe/load.
    /// Empty or 1 element for manual picks.
    public let candidates: [Source]
    /// Expected movie/episode duration in seconds, used for post-load placeholder clip detection.
    public let runtimeSec: Double?
    /// Episode IDs marked as anime filler so Up Next / Next / Previous can skip them when `animeSkipFiller` is enabled.
    public var fillerEpisodeIDs: Set<String> = []

    public init(
        card: Card,
        videoId: String,
        subtitle: String? = nil,
        season: UInt32? = nil,
        episode: UInt32? = nil,
        episodeTitle: String? = nil,
        source: Source,
        resumeAt: Double = 0,
        episodes: [Episode] = [],
        isAnime: Bool = false,
        candidates: [Source] = [],
        runtimeSec: Double? = nil,
        fillerEpisodeIDs: Set<String> = []
    ) {
        self.isAnime = isAnime
        self.id = "\(card.id)|\(videoId)|\(source.url)"
        self.card = card
        self.videoId = videoId
        self.subtitle = subtitle
        self.season = season
        self.episode = episode
        self.episodeTitle = episodeTitle
        self.source = source
        self.resumeAt = resumeAt
        self.episodes = episodes
        self.candidates = candidates
        self.runtimeSec = runtimeSec
        self.fillerEpisodeIDs = fillerEpisodeIDs
    }

    /// Returns a copy with a different active `source` (used when failover or manual switch changes streams).
    public func withSource(_ nextSource: Source, resumeAt: Double? = nil, candidates: [Source]? = nil) -> PlaybackSessionRequest {
        PlaybackSessionRequest(
            card: card,
            videoId: videoId,
            subtitle: subtitle,
            season: season,
            episode: episode,
            episodeTitle: episodeTitle,
            source: nextSource,
            resumeAt: resumeAt ?? self.resumeAt,
            episodes: episodes,
            isAnime: isAnime,
            candidates: candidates ?? self.candidates,
            runtimeSec: runtimeSec,
            fillerEpisodeIDs: fillerEpisodeIDs
        )
    }

    /// Next regular episode in the series after `videoId`, skipping anime filler episodes when `animeSkipFiller` is on.
    public var nextEpisode: Episode? {
        nextEpisode(skipFiller: isAnime && UserDefaults.standard.bool(forKey: "polarity.prefs.animeSkipFiller"))
    }

    /// Next regular episode in the series after `videoId`, optionally skipping `fillerEpisodeIDs`.
    public func nextEpisode(skipFiller: Bool) -> Episode? {
        guard let idx = episodes.firstIndex(where: { $0.id == videoId }) else { return nil }
        let current = episodes[idx]
        let shouldSkipFiller = skipFiller && isAnime && !fillerEpisodeIDs.isEmpty
        return episodes[(idx + 1)...].first { ep in
            let matchesSeasonKind = current.season == 0 ? ep.season == 0 : ep.season != 0
            guard matchesSeasonKind else { return false }
            if shouldSkipFiller, fillerEpisodeIDs.contains(ep.id) {
                return false
            }
            return true
        }
    }

    /// Previous regular episode in the series before `videoId`, skipping anime filler episodes when `animeSkipFiller` is on.
    public var previousEpisode: Episode? {
        previousEpisode(skipFiller: isAnime && UserDefaults.standard.bool(forKey: "polarity.prefs.animeSkipFiller"))
    }

    /// Previous regular episode in the series before `videoId`, optionally skipping `fillerEpisodeIDs`.
    public func previousEpisode(skipFiller: Bool) -> Episode? {
        guard let idx = episodes.firstIndex(where: { $0.id == videoId }), idx > 0 else { return nil }
        let current = episodes[idx]
        let shouldSkipFiller = skipFiller && isAnime && !fillerEpisodeIDs.isEmpty
        return episodes[..<idx].last { ep in
            let matchesSeasonKind = current.season == 0 ? ep.season == 0 : ep.season != 0
            guard matchesSeasonKind else { return false }
            if shouldSkipFiller, fillerEpisodeIDs.contains(ep.id) {
                return false
            }
            return true
        }
    }
}

/// Lightweight in-memory session reliability tracker that demotes recently failed stream URLs
/// and add-ons for 5 minutes so repeat plays immediately prefer healthy streams.
@MainActor
public final class SourceReliabilityTracker {
    public static let shared = SourceReliabilityTracker()

    private let ttl: TimeInterval
    private var failedURLs: [String: Date] = [:]
    private var failedAddons: [String: Date] = [:]

    public init(ttl: TimeInterval = 300) {
        self.ttl = ttl
    }

    public func recordFailure(source: Source, now: Date = Date()) {
        if !source.url.isEmpty {
            failedURLs[source.url] = now
        }
        let addon = source.addon.trimmingCharacters(in: .whitespacesAndNewlines)
        if !addon.isEmpty {
            failedAddons[addon] = now
        }
    }

    public func recordSuccess(source: Source) {
        failedURLs.removeValue(forKey: source.url)
        let addon = source.addon.trimmingCharacters(in: .whitespacesAndNewlines)
        if !addon.isEmpty {
            failedAddons.removeValue(forKey: addon)
        }
    }

    public func isURLRecentlyFailed(_ url: String, now: Date = Date()) -> Bool {
        guard let ts = failedURLs[url] else { return false }
        if now.timeIntervalSince(ts) > ttl {
            failedURLs.removeValue(forKey: url)
            return false
        }
        return true
    }

    public func isAddonRecentlyFailed(_ addon: String, now: Date = Date()) -> Bool {
        let key = addon.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty, let ts = failedAddons[key] else { return false }
        if now.timeIntervalSince(ts) > ttl {
            failedAddons.removeValue(forKey: key)
            return false
        }
        return true
    }

    public func clear() {
        failedURLs.removeAll()
        failedAddons.removeAll()
    }
}

/// Canonical identity & continuity metadata extracted from a stream's `streamJson`
/// (mirrors `src/lib/playback/savedSource.ts::sourceKey`).
public enum SourceIdentity {
    private static func jsonObject(from streamJson: String) -> [String: Any]? {
        guard !streamJson.isEmpty,
              let data = streamJson.data(using: .utf8),
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return nil }
        return json
    }

    private static func nonEmptyString(_ raw: Any?) -> String? {
        guard let str = raw as? String else { return nil }
        let trimmed = str.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    /// Canonical stream key: `url` → `infoHash.lowercased()#fileIdx` (missing index = 0) → `ytId` → `externalUrl`.
    public static func key(streamJson: String, fallbackURL: String? = nil) -> String? {
        if let json = jsonObject(from: streamJson) {
            if let url = nonEmptyString(json["url"]) { return url }
            if let hash = nonEmptyString(json["infoHash"]) {
                let fileIdx: Int
                if let n = json["fileIdx"] as? Int {
                    fileIdx = n
                } else if let n = json["fileIdx"] as? NSNumber {
                    fileIdx = n.intValue
                } else {
                    fileIdx = 0
                }
                return "\(hash.lowercased())#\(fileIdx)"
            }
            if let ytId = nonEmptyString(json["ytId"]) { return ytId }
            if let ext = nonEmptyString(json["externalUrl"]) { return ext }
        }
        return nonEmptyString(fallbackURL)
    }

    public static func key(for source: Source) -> String? {
        key(streamJson: source.streamJson, fallbackURL: source.url)
    }

    public static func infoHash(streamJson: String) -> String? {
        guard let json = jsonObject(from: streamJson),
              let hash = nonEmptyString(json["infoHash"])
        else { return nil }
        return hash.lowercased()
    }

    public static func bingeGroup(streamJson: String) -> String? {
        guard let json = jsonObject(from: streamJson),
              let hints = json["behaviorHints"] as? [String: Any],
              let group = nonEmptyString(hints["bingeGroup"])
        else { return nil }
        return group
    }

    /// Parses `(season, episode)` from standard IMDb (`tt123:1:4`) or Kitsu (`kitsu:123:4`) video IDs.
    public static func parseSeasonEpisode(from videoId: String) -> (season: UInt32?, episode: UInt32?) {
        let parts = videoId.split(separator: ":")
        if parts.count == 3, parts[0].hasPrefix("tt"),
           let s = UInt32(parts[1]), let e = UInt32(parts[2]) {
            return (s, e)
        }
        if parts.count == 3, parts[0] == "kitsu",
           let e = UInt32(parts[2]) {
            return (nil, e)
        }
        return (nil, nil)
    }
}

/// The resolved "Last used" source match for a source list (exact video or previous episode in a series).
public struct LastUsedMatch: Sendable, Equatable {
    public enum SeriesVia: Sendable, Equatable {
        case infoHash
        case bingeGroup
    }

    public enum Kind: Sendable, Equatable {
        case exact
        case series(via: SeriesVia, season: UInt32?, episode: UInt32?)
    }

    public let key: String
    public let kind: Kind

    public init(key: String, kind: Kind) {
        self.key = key
        self.kind = kind
    }

    private func shortEpisodeCode(season: UInt32?, episode: UInt32?, currentVideoId: String) -> String? {
        guard let episode else { return nil }
        let curSeason = SourceIdentity.parseSeasonEpisode(from: currentVideoId).season
        if season == nil || (curSeason != nil && curSeason == season) {
            return PolarL10n.format("detail.ratings.epShort", defaultValue: "E%1$lld", Int64(episode))
        }
        if let season {
            return PolarL10n.format("media.seasonEpisode", defaultValue: "S%1$lld, E%2$lld", Int64(season), Int64(episode))
        }
        return PolarL10n.format("detail.ratings.epShort", defaultValue: "E%1$lld", Int64(episode))
    }

    private func fullEpisodeCode(season: UInt32?, episode: UInt32?) -> String? {
        guard let episode else { return nil }
        if let season {
            return PolarL10n.format("media.seasonEpisode", defaultValue: "S%1$lld, E%2$lld", Int64(season), Int64(episode))
        }
        return PolarL10n.format("detail.ratings.epShort", defaultValue: "E%1$lld", Int64(episode))
    }

    /// Concise detail-line label ("Last used" or "Used on E4" / "Used on S1, E4").
    public func detailLabel(currentVideoId: String, forTV: Bool = false) -> String {
        switch kind {
        case .exact:
            return forTV
                ? PolarL10n.string("apple_player.tvSourceLastUsed", defaultValue: "Last used")
                : PolarL10n.string("apple_detail.sourceLastUsed", defaultValue: "Last used")
        case let .series(_, season, episode):
            if let code = shortEpisodeCode(season: season, episode: episode, currentVideoId: currentVideoId) {
                return forTV
                    ? PolarL10n.format("apple_player.tvSourceUsedOn", defaultValue: "Used on %1$@", code)
                    : PolarL10n.format("apple_detail.sourceUsedOn", defaultValue: "Used on %1$@", code)
            }
            return forTV
                ? PolarL10n.string("apple_player.tvSourceLastUsed", defaultValue: "Last used")
                : PolarL10n.string("apple_detail.sourceLastUsed", defaultValue: "Last used")
        }
    }

    /// Descriptive Source Info value explaining why this source is marked.
    public func infoValue() -> String {
        switch kind {
        case .exact:
            return PolarL10n.string("apple_detail.sourceInfoLastUsedValue", defaultValue: "Last used source for this video")
        case let .series(via, season, episode):
            guard let code = fullEpisodeCode(season: season, episode: episode) else {
                return PolarL10n.string("apple_detail.sourceInfoLastUsedValue", defaultValue: "Last used source for this video")
            }
            switch via {
            case .infoHash:
                return PolarL10n.format("apple_detail.sourceInfoSameRelease", defaultValue: "Same release as %1$@", code)
            case .bingeGroup:
                return PolarL10n.format("apple_detail.sourceInfoSameGroup", defaultValue: "Same add-on series group as %1$@", code)
            }
        }
    }
}

/// Resolves the single "Last used" source in display order from synced `Resume` progress entries
/// (mirrors `src/lib/playback/savedSource.ts::lastUsedSource`).
public enum LastUsedResolver {
    public static func resolve(
        progress: [Resume],
        metaId: String,
        videoId: String,
        items: [ScoredSourceItem],
        isSeries: Bool
    ) -> LastUsedMatch? {
        guard !progress.isEmpty, !items.isEmpty else { return nil }

        // 1. Exact video match by canonical SourceIdentity key.
        if let exact = progress.first(where: { $0.metaId == metaId && $0.videoId == videoId }),
           let savedKey = SourceIdentity.key(streamJson: exact.streamJson) {
            if items.contains(where: { !$0.source.otherEpisode && SourceIdentity.key(for: $0.source) == savedKey }) {
                return LastUsedMatch(key: savedKey, kind: .exact)
            }
        }

        // 2. Series continuity match (skip non-series, link IDs, local file IDs).
        guard isSeries,
              !metaId.hasPrefix("link:"),
              !metaId.hasPrefix("file:")
        else { return nil }

        let latestOther = progress
            .filter { $0.metaId == metaId && $0.videoId != videoId && !$0.streamJson.isEmpty }
            .max(by: { $0.updatedAt < $1.updatedAt })
        guard let latestOther else { return nil }

        let prevHash = SourceIdentity.infoHash(streamJson: latestOther.streamJson)
        let prevBinge = SourceIdentity.bingeGroup(streamJson: latestOther.streamJson)
        guard prevHash != nil || prevBinge != nil else { return nil }

        let parsed = SourceIdentity.parseSeasonEpisode(from: latestOther.videoId)
        let fromSeason = latestOther.season ?? parsed.season
        let fromEpisode = latestOther.episode ?? parsed.episode

        if let prevHash {
            for item in items where !item.source.otherEpisode {
                if SourceIdentity.infoHash(streamJson: item.source.streamJson) == prevHash,
                   let key = SourceIdentity.key(for: item.source) {
                    return LastUsedMatch(
                        key: key,
                        kind: .series(via: .infoHash, season: fromSeason, episode: fromEpisode)
                    )
                }
            }
        }

        if let prevBinge {
            for item in items where !item.source.otherEpisode {
                if SourceIdentity.bingeGroup(streamJson: item.source.streamJson) == prevBinge,
                   let key = SourceIdentity.key(for: item.source) {
                    return LastUsedMatch(
                        key: key,
                        kind: .series(via: .bingeGroup, season: fromSeason, episode: fromEpisode)
                    )
                }
            }
        }

        return nil
    }

    /// Moves the first item matching `matchKey` to index 0 when `canLift` returns true.
    public static func liftingFirst(
        _ items: [ScoredSourceItem],
        matchingKey matchKey: String?,
        canLift: (ScoredSourceItem) -> Bool
    ) -> [ScoredSourceItem] {
        guard let matchKey, items.count > 1,
              let idx = items.firstIndex(where: { SourceIdentity.key(for: $0.source) == matchKey }),
              idx > 0,
              canLift(items[idx])
        else { return items }
        var reordered = items
        let lifted = reordered.remove(at: idx)
        reordered.insert(lifted, at: 0)
        return reordered
    }
}

/// Builds a ranked, deduplicated candidate queue for Auto-Pick / Resume / Up Next
/// (`src/components/player/useSource.ts` + `sources.ts:autoPickOrder` + `savedSource.ts`).
public enum SourceAutoPickPlanner {
    /// Extracts `behaviorHints.bingeGroup` from a source's `streamJson` when present.
    public static func extractBingeGroup(from streamJson: String) -> String? {
        SourceIdentity.bingeGroup(streamJson: streamJson)
    }

    /// Extracts the last-played stream identity key (URL or torrent/YouTube key) for `videoId` from saved progress entries (`savedSource.ts`).
    public static func extractSavedURL(from progress: [Resume], videoId: String) -> String? {
        guard let match = progress.first(where: { $0.videoId == videoId }) else { return nil }
        return SourceIdentity.key(streamJson: match.streamJson)
    }

    /// Builds an ordered failover queue prioritizing:
    /// 1. Saved stream on Resume (if still present, non-`otherEpisode`, and not recently failed)
    /// 2. Matching `bingeGroup` on Up Next (non-`otherEpisode`, non-CAM, not recently failed)
    /// 3. Healthy filtered Best Match → non-CAM fallback → non-`otherEpisode` fallback
    /// 4. Recently failed add-ons (not failed URLs) as backup
    /// 5. Recently failed URLs only if nothing else remains.
    @MainActor
    public static func buildCandidates(
        from rawItems: [ScoredSourceItem],
        settings: PolarSettingsDocument,
        isAnime: Bool,
        hideAnime4k: Bool = false,
        savedSourceURL: String? = nil,
        preferredBingeGroup: String? = nil,
        tracker: SourceReliabilityTracker? = nil,
        maxCandidates: Int = 8
    ) -> [Source] {
        guard !rawItems.isEmpty, maxCandidates > 0 else { return [] }

        let pool: [ScoredSourceItem]
        if isAnime && hideAnime4k {
            let non4k = rawItems.filter { $0.quality.resolution != 2160 }
            pool = non4k.isEmpty ? rawItems : non4k
        } else {
            pool = rawItems
        }

        let playable = pool.filter { !$0.source.otherEpisode && !$0.source.url.isEmpty }
        guard !playable.isEmpty else { return [] }

        let filter = SourceFilterState.defaultFilter(for: pool, settings: settings, isAnime: isAnime)
        let filtered = filter.apply(to: pool).filter { !$0.source.otherEpisode && !$0.source.url.isEmpty }

        let tierA = filtered.filter { !$0.quality.lowQualitySource }
        let tierB = playable.filter { !$0.quality.lowQualitySource }
        let tierC = playable

        let activeTracker = tracker ?? .shared
        var ordered: [Source] = []
        var seenURLs: Set<String> = []

        func appendIfNew(_ source: Source) {
            guard ordered.count < maxCandidates, !source.url.isEmpty, !seenURLs.contains(source.url) else { return }
            seenURLs.insert(source.url)
            ordered.append(source)
        }

        // 1. Saved stream on Resume (only if URL hasn't just failed in this session)
        if let savedKey = savedSourceURL, !savedKey.isEmpty,
           let saved = playable.first(where: {
               $0.source.url == savedKey || SourceIdentity.key(for: $0.source) == savedKey
           }),
           !activeTracker.isURLRecentlyFailed(saved.source.url) {
            appendIfNew(saved.source)
        }

        // 2. Matching bingeGroup on Up Next (non-CAM, non-failed URL)
        if let binge = preferredBingeGroup, !binge.isEmpty {
            let bingePool = tierA.isEmpty ? tierB : tierA
            for item in bingePool where !activeTracker.isURLRecentlyFailed(item.source.url) {
                if extractBingeGroup(from: item.source.streamJson) == binge {
                    appendIfNew(item.source)
                }
            }
        }

        // Collect deduplicated base ranking across Tier A -> Tier B -> Tier C
        var ranked: [Source] = []
        var rankedSeen: Set<String> = []
        for tier in [tierA, tierB, tierC] {
            for item in tier {
                if rankedSeen.insert(item.source.url).inserted {
                    ranked.append(item.source)
                }
            }
        }

        // 3. Healthy streams (neither URL nor add-on recently failed)
        for src in ranked where !activeTracker.isURLRecentlyFailed(src.url) && !activeTracker.isAddonRecentlyFailed(src.addon) {
            appendIfNew(src)
        }
        // 4. Streams from recently failed add-ons whose specific URL hasn't failed
        for src in ranked where !activeTracker.isURLRecentlyFailed(src.url) {
            appendIfNew(src)
        }
        // 5. Last resort: recently failed URLs (if nothing else exists)
        for src in ranked {
            appendIfNew(src)
        }

        return ordered
    }

    /// Selects the next candidate index to try during failover: prioritizes the first remaining candidate
    /// from an add-on that hasn't failed yet in this session (cross-addon failover), falling back to index 0.
    public static func nextCrossAddonIndex(in remaining: [Source], failedAddons: Set<String>) -> Int {
        guard !remaining.isEmpty else { return 0 }
        if let idx = remaining.firstIndex(where: {
            let addon = $0.addon.trimmingCharacters(in: .whitespacesAndNewlines)
            return addon.isEmpty || !failedAddons.contains(addon)
        }) {
            return idx
        }
        return 0
    }
}

public enum PlaybackTimeFormat {
    public static func clock(_ seconds: Double) -> String {
        guard seconds.isFinite, seconds > 0 else { return "0:00" }
        let total = Int(seconds.rounded(.down))
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 {
            return String(format: "%d:%02d:%02d", h, m, s)
        }
        return String(format: "%d:%02d", m, s)
    }
}

/// What Settings asks of the player (Playback, Subtitles & Audio, Anime), resolved for one title.
public struct PlayerPreferences: Equatable, Sendable {
    public var autoplayNext = true
    public var countdownSeconds = 8
    /// The up-next prompt at the credits (or the last 15 s); off, only when the episode ends.
    public var nextUpAtCredits = true
    public var autoSkipIntro = false
    public var autoSkipRecap = false
    public var resume = true
    public var resumeRewind: Double = 0
    public var startSpeed: Double = 1
    public var seekStep: Int = 10
    public var seekPreviews: Bool = true
    /// ISO 639-1 audio language to pick when the file has it ("" = the file's default).
    public var audioLanguage = ""
    /// ISO 639-1 subtitle language ("" = subtitles off).
    public var subtitleLanguage = ""
    /// Subtitles only when the audio isn't already in the subtitle language.
    public var subtitlesForeignOnly = false

    // Subtitle style
    public var subtitleSize = 100
    public var subtitleRaise = 0
    public var subtitleColor = "#FFFFFF"
    public var subtitleOpacity = 100
    public var subtitleOutline = "thin"
    public var subtitleOutlineColor = "#000000"
    public var subtitleBackground = 0
    public var subtitleFont = "Helvetica Neue"
    public var subtitleFontFromSubtitles = true
    public var subtitleDelay: Double = 0.0

    public init() {}

    /// Two-letter base of a track or setting language ("eng" → "en", "pt-BR" → "pt").
    /// A saved language as the other apps write it: an ISO 639-2 code (earlier iOS builds) becomes ISO 639-1,
    /// anything else (`pt-BR`, `original`, `same`) stays.
    /// The faces each platform saves as its default subtitle font (`SubtitleSettings.tsx`): any of them means
    /// this device's own default.
    public static let platformDefaultFonts = ["Helvetica Neue", "Segoe UI Semibold"]

    /// The subtitle face to give mpv here.
    public var subtitleFontFace: String {
        subtitleFont.isEmpty || subtitleFont == "System" || Self.platformDefaultFonts.contains(subtitleFont) ? "Helvetica Neue" : subtitleFont
    }

    public static func migrated(_ code: String) -> String {
        let raw = code.trimmingCharacters(in: .whitespaces)
        guard raw.count == 3, !["same"].contains(raw) else { return raw }
        let mapped = base(raw)
        return mapped.count == 2 ? mapped : raw
    }

    public static func base(_ code: String?) -> String {
        guard let raw = code?.trimmingCharacters(in: .whitespaces).lowercased(), !raw.isEmpty else { return "" }
        let three: [String: String] = [
            "eng": "en", "spa": "es", "spn": "es", "fre": "fr", "fra": "fr", "ger": "de", "deu": "de", "ita": "it",
            "por": "pt", "pob": "pt", "dut": "nl", "nld": "nl", "pol": "pl", "rus": "ru", "jpn": "ja", "kor": "ko",
            "chi": "zh", "zho": "zh", "ara": "ar", "tur": "tr", "swe": "sv", "dan": "da", "nor": "no", "fin": "fi",
            "cze": "cs", "ces": "cs", "hun": "hu", "rum": "ro", "ron": "ro", "gre": "el", "ell": "el", "heb": "he",
            "hin": "hi", "tha": "th", "vie": "vi", "ind": "id", "ukr": "uk",
        ]
        if let mapped = three[raw] { return mapped }
        return String(raw.split(separator: "-").first ?? Substring(raw))
    }
}
