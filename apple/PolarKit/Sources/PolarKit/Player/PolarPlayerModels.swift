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
    public let lang: String?
    public let selected: Bool

    public init(id: Int, kind: String, label: String, lang: String? = nil, selected: Bool) {
        self.id = id
        self.kind = kind
        self.label = label
        self.lang = lang
        self.selected = selected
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
            var parts: [String] = []
            if let title = item["title"] as? String, !title.isEmpty { parts.append(title) }
            if let lang { parts.append(lang.uppercased()) }
            if let codec = item["codec"] as? String, !codec.isEmpty { parts.append(codec) }
            let label = parts.isEmpty ? "Track \(id)" : parts.joined(separator: " · ")
            return PlaybackTrack(
                id: id,
                kind: kind,
                label: label,
                lang: lang,
                selected: (item["selected"] as? Bool) ?? false
            )
        }
    }
}

/// Live subtitle appearance controls applied directly to mpv properties.
public struct SubtitleAppearance: Equatable, Sendable {
    /// Multiplier (`0.6` ... `1.8`).
    public var scale: Double = 1.0
    /// Offset in seconds (`-10.0` ... `+10.0`).
    public var delaySeconds: Double = 0.0
    /// Vertical position percent from top (`60` ... `100`).
    public var verticalPosition: Int = 95

    public init(scale: Double = 1.0, delaySeconds: Double = 0.0, verticalPosition: Int = 95) {
        self.scale = scale
        self.delaySeconds = delaySeconds
        self.verticalPosition = verticalPosition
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

    public init(
        dialogueBoost: Bool = false,
        volumeLeveling: Bool = false,
        drcProfile: PlayerDrcProfile = .livingRoom,
        deband: PlayerDebandMode = .off,
        hwdec: Bool = true,
        zoomFill: Bool = false
    ) {
        self.dialogueBoost = dialogueBoost
        self.volumeLeveling = volumeLeveling
        self.drcProfile = drcProfile
        self.deband = deband
        self.hwdec = hwdec
        self.zoomFill = zoomFill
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
}

/// Active skip segment (intro / recap) matching the current playhead.
public struct SkipSegmentHit: Equatable, Sendable {
    public enum Kind: String, Sendable {
        case intro = "Skip Intro"
        case recap = "Skip Recap"
    }

    public let kind: Kind
    public let startSeconds: Double
    public let endSeconds: Double

    public static func active(at position: Double, in segments: SkipSegments?) -> SkipSegmentHit? {
        guard let segments else { return nil }
        if let recap = segments.recap, position >= recap.start, position < recap.end - 1.0 {
            return SkipSegmentHit(kind: .recap, startSeconds: recap.start, endSeconds: recap.end)
        }
        if let intro = segments.intro, position >= intro.start, position < intro.end - 1.0 {
            return SkipSegmentHit(kind: .intro, startSeconds: intro.start, endSeconds: intro.end)
        }
        return nil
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
        isAnime: Bool = false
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
    }

    /// Next regular episode in the series after `videoId`, if any.
    public var nextEpisode: Episode? {
        guard let idx = episodes.firstIndex(where: { $0.id == videoId }) else { return nil }
        let current = episodes[idx]
        return episodes[(idx + 1)...].first { ep in
            current.season == 0 ? ep.season == 0 : ep.season != 0
        }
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
