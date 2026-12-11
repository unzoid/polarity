import Foundation
import Observation
import PolarFFI
import SwiftUI

/// Typed Swift mirror of `crates/app/src/store.rs::Settings` persisted through
/// `PolarClient.settingsJson()` / `updateSettingsJson(_:)` while preserving unknown keys.
public struct PolarSettingsDocument: Equatable, Sendable {
    // Playback
    public var autoplayNext: Bool = true
    public var autoplayCountdown: Int = 8
    public var stillWatchingAfter: Int = 0
    public var nextUpTiming: String = "credits"
    public var autoSkip: Bool = false
    public var autoSkipRecaps: Bool = false
    public var resumePlayback: Bool = true
    public var resumeRewind: Int = 0
    public var watchedThreshold: Int = 92
    public var seekStep: Int = 10
    public var controlsHideSecs: Int = 3
    public var timeDisplay: String = "remaining"
    public var rememberSpeed: Bool = false
    public var playbackSpeed: Double = 1.0
    public var seekPreviews: Bool = true

    // Subtitles & Languages
    public var audioLanguage: String = ""
    public var subtitleLanguage: String = ""
    public var subtitleMode: String = "always"
    public var subtitleSize: Int = 100
    public var subtitleRaise: Int = 0
    public var subtitleColor: String = "#FFFFFF"
    public var subtitleOpacity: Int = 100
    public var subtitleOutline: String = "thin"
    public var subtitleOutlineColor: String = "#000000"
    public var subtitleBackground: Int = 0
    public var subtitleFont: String = "Helvetica Neue"
    public var subtitleFontFromSubtitles: Bool = true

    // Sources
    public var autoPickSource: Bool = true
    public var sourceSort: String = "best"
    public var sourceAutoTags: [String] = []
    public var maxResolution: Int = 0
    public var maxMovieSizeGb: Double = 0
    public var maxEpisodeSizeGb: Double = 0
    public var hideCam: Bool = true
    public var preferScreenResolution: Bool = true
    public var sourceFiltersHide: Bool = false
    public var excludeKeywords: String = ""

    // Anime
    public var animeAudioLanguage: String = "same"
    public var animeSubtitleLanguage: String = "same"
    public var tmdbAnimeCatalogs: Bool = true
    public var animeNo4k: Bool = false

    // Services & Ratings
    public var language: String = "en-US"
    public var tmdbEnabled: Bool = true
    public var ratingsEnabled: Bool = true
    public var ratingsOnHero: Bool = false
    public var ratingsImdb: Bool = true
    public var ratingsTmdb: Bool = true
    public var ratingsRottenTomatoes: Bool = true
    public var ratingsMetacritic: Bool = true
    public var ratingsTrakt: Bool = true
    public var ratingsLetterboxd: Bool = true
    public var ratingsAudience: Bool = true
    public var ratingsMal: Bool = true

    // Appearance & Browsing
    /// Interface display language (`""` = follow system language, or one of the 25 supported BCP 47 codes).
    /// Completely separate from `language`, which controls TMDB metadata and regional certifications.
    public var displayLanguage: String = ""
    public var accentColor: String = PolarColors.defaultAccentHex
    public var theme: String = "polar"
    public var colorScheme: String = "dark"
    public var cardSize: String = "medium"
    public var showCardTitles: Bool = true
    public var showCardDetails: Bool = true
    public var showCardRatings: Bool = true
    public var cardRatingPosition: String = "poster"
    public var ratingColors: Bool = false
    public var episodeLayout: String = "row"
    public var uiFont: String = "polarity"
    public var reduceMotion: String = "system"
    public var heroAutoplay: Bool = true
    public var showContinueWatching: Bool = true
    public var hideEpisodeThumbs: Bool = false
    public var hideEpisodeDescriptions: Bool = false
    public var startPage: String = "home"
    public var trailerAutoplay: Bool = true
    public var trailerSound: Bool = false
    public var showCalendar: Bool = true

    public init() {}

    public var resolvedColorScheme: ColorScheme? {
        switch colorScheme {
        case "light": .light
        case "system": nil
        default: .dark
        }
    }

    /// Normalized accent hex routed through `PolarColors.resolveAccent(theme:accentColor:)` so
    /// legacy synced themes and old defaults migrate cleanly to Polarity Indigo (`#5E5CE6`).
    public var resolvedAccentHex: String {
        PolarColors.resolveAccent(theme: theme, accentColor: accentColor)
    }

    public var resolvedAccentColor: Color {
        Color(polarHex: resolvedAccentHex)
    }

    /// Synchronizes local `polarity.prefs.*` video tuning preferences (including `polarity.prefs.buffer`)
    /// with `PlayerTuneState` so Settings and the in-player tune sheet stay aligned.
    public static func syncVideoPreferencesFromTune(defaults: UserDefaults = .standard) -> (
        hwdec: Bool,
        deband: String,
        bufferSize: String,
        hdrOutput: String
    ) {
        let tune = PlayerTuneState.loadSaved(from: defaults)
        let deband: String = switch tune.deband {
        case .auto: "auto"
        case .on: "on"
        case .off: "off"
        }
        let hdrOutput: String = switch tune.hdrMode {
        case .hdr: "screen"
        case .sdr: "sdr"
        case .auto: "auto"
        }
        return (tune.hwdec, deband, tune.bufferPreset.rawValue, hdrOutput)
    }

    /// Persists video tuning fields (including `bufferSize` / `polarity.prefs.buffer`) into `PlayerTuneState`.
    public static func syncVideoPreferencesToTune(
        hwdec: Bool,
        deband: String,
        bufferSize: String,
        hdrOutput: String,
        defaults: UserDefaults = .standard
    ) {
        var tune = PlayerTuneState.loadSaved(from: defaults)
        tune.hwdec = hwdec
        tune.deband = switch deband {
        case "auto": .auto
        case "on": .on
        default: .off
        }
        tune.bufferPreset = PlayerBufferPreset(rawValue: bufferSize) ?? .normal
        tune.hdrMode = switch hdrOutput {
        case "screen", "hdr": .hdr
        case "sdr": .sdr
        default: .auto
        }
        tune.save(to: defaults)
    }

    private static let animeNo4kKeyPrefix = "polarity.prefs.animeNo4k"

    /// Space-scoped `UserDefaults` key persisting `animeNo4k` independently per profile/account
    /// space so Rust `update_settings_json` dropping unknown keys never wipes the preference.
    public static func animeNo4kStorageKey(for space: String) -> String {
        let normalized = space.trimmingCharacters(in: .whitespacesAndNewlines)
        let target = normalized.isEmpty ? "local" : normalized
        return "\(animeNo4kKeyPrefix).\(target)"
    }

    /// Reads the persisted space-scoped `animeNo4k` value (migrating the legacy global key for `"local"`).
    public static func persistedAnimeNo4k(for space: String, defaults: UserDefaults = .standard) -> Bool? {
        let scopedKey = animeNo4kStorageKey(for: space)
        if let value = defaults.object(forKey: scopedKey) as? Bool {
            return value
        }
        let normalized = space.trimmingCharacters(in: .whitespacesAndNewlines)
        if normalized.isEmpty || normalized == "local",
           let legacy = defaults.object(forKey: animeNo4kKeyPrefix) as? Bool {
            defaults.set(legacy, forKey: scopedKey)
            return legacy
        }
        return nil
    }

    /// Persists `animeNo4k` scoped to `space` and keeps the legacy `"polarity.prefs.animeNo4k"` key in sync.
    public static func persistAnimeNo4k(_ value: Bool, for space: String, defaults: UserDefaults = .standard) {
        defaults.set(value, forKey: animeNo4kStorageKey(for: space))
        defaults.set(value, forKey: animeNo4kKeyPrefix)
    }

    /// Removes persisted space-scoped `animeNo4k` state (e.g. on profile deletion or sign-out).
    public static func clearPersistedAnimeNo4k(for space: String, defaults: UserDefaults = .standard) {
        let normalized = space.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !normalized.isEmpty else { return }
        defaults.removeObject(forKey: animeNo4kStorageKey(for: normalized))
    }

    /// Synchronizes the `animeNo4k` preference with the legacy `@AppStorage("polarity.prefs.animeNo4k")` key
    /// so screens reading either source remain consistent.
    public static func syncAnimeNo4kPreference(_ value: Bool, defaults: UserDefaults = .standard) {
        defaults.set(value, forKey: animeNo4kKeyPrefix)
    }

    /// The player's preferences for one title: Settings → Anime's languages stand in for an anime's.
    public func playerPreferences(isAnime: Bool) -> PlayerPreferences {
        var p = PlayerPreferences()
        p.autoplayNext = autoplayNext
        p.countdownSeconds = max(3, autoplayCountdown)
        p.nextUpAtCredits = nextUpTiming != "end"
        p.autoSkipIntro = autoSkip
        p.autoSkipRecap = autoSkipRecaps
        p.resume = resumePlayback
        p.resumeRewind = Double(max(0, resumeRewind))
        p.startSpeed = playbackSpeed > 0 ? playbackSpeed : 1
        p.seekStep = seekStep
        p.seekPreviews = seekPreviews
        let audio = isAnime && animeAudioLanguage != "same" ? animeAudioLanguage : audioLanguage
        let subs = isAnime && animeSubtitleLanguage != "same" ? animeSubtitleLanguage : subtitleLanguage
        p.audioLanguage = audio == "original" ? "" : PlayerPreferences.base(audio)
        p.subtitleLanguage = PlayerPreferences.base(subs)
        p.subtitlesForeignOnly = subtitleMode == "foreign"
        p.subtitleSize = subtitleSize
        p.subtitleRaise = subtitleRaise
        p.subtitleColor = subtitleColor
        p.subtitleOpacity = subtitleOpacity
        p.subtitleOutline = subtitleOutline
        p.subtitleOutlineColor = subtitleOutlineColor
        p.subtitleBackground = subtitleBackground
        p.subtitleFont = subtitleFont
        p.subtitleFontFromSubtitles = subtitleFontFromSubtitles
        return p
    }

    private static func jsonBool(_ dict: [String: Any], _ key: String) -> Bool? {
        guard let num = dict[key] as? NSNumber, CFGetTypeID(num) == CFBooleanGetTypeID() else {
            return nil
        }
        return num.boolValue
    }

    private static func jsonInt(_ dict: [String: Any], _ key: String) -> Int? {
        guard let num = dict[key] as? NSNumber, CFGetTypeID(num) != CFBooleanGetTypeID() else {
            return nil
        }
        return num.intValue
    }

    private static func jsonDouble(_ dict: [String: Any], _ key: String) -> Double? {
        guard let num = dict[key] as? NSNumber, CFGetTypeID(num) != CFBooleanGetTypeID() else {
            return nil
        }
        return num.doubleValue
    }

    public static func from(jsonString: String) -> PolarSettingsDocument {
        guard let data = jsonString.data(using: .utf8),
              let raw = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return PolarSettingsDocument()
        }
        var doc = PolarSettingsDocument()
        doc.autoplayNext = jsonBool(raw, "autoplayNext") ?? doc.autoplayNext
        doc.autoplayCountdown = jsonInt(raw, "autoplayCountdown") ?? doc.autoplayCountdown
        doc.stillWatchingAfter = jsonInt(raw, "stillWatchingAfter") ?? doc.stillWatchingAfter
        doc.nextUpTiming = raw["nextUpTiming"] as? String ?? doc.nextUpTiming
        doc.autoSkip = jsonBool(raw, "autoSkip") ?? doc.autoSkip
        // In Rust `autoSkipRecaps: Option<bool>`, null/omitted inherits `autoSkip` (matches Desktop PlaybackPage.tsx).
        doc.autoSkipRecaps = jsonBool(raw, "autoSkipRecaps") ?? doc.autoSkip
        doc.resumePlayback = jsonBool(raw, "resumePlayback") ?? doc.resumePlayback
        doc.resumeRewind = jsonInt(raw, "resumeRewind") ?? doc.resumeRewind
        doc.watchedThreshold = jsonInt(raw, "watchedThreshold") ?? doc.watchedThreshold
        doc.seekStep = jsonInt(raw, "seekStep") ?? doc.seekStep
        doc.controlsHideSecs = jsonInt(raw, "controlsHideSecs") ?? doc.controlsHideSecs
        doc.timeDisplay = raw["timeDisplay"] as? String ?? doc.timeDisplay
        if doc.timeDisplay == "total" { doc.timeDisplay = "elapsed" }
        doc.rememberSpeed = jsonBool(raw, "rememberSpeed") ?? doc.rememberSpeed
        doc.playbackSpeed = jsonDouble(raw, "playbackSpeed") ?? doc.playbackSpeed
        doc.seekPreviews = jsonBool(raw, "seekPreviews") ?? doc.seekPreviews

        doc.audioLanguage = raw["audioLanguage"] as? String ?? doc.audioLanguage
        doc.subtitleLanguage = raw["subtitleLanguage"] as? String ?? doc.subtitleLanguage
        doc.subtitleMode = raw["subtitleMode"] as? String ?? doc.subtitleMode
        // Earlier iOS builds wrote ISO 639-2 codes and an "off" mode the other apps don't know.
        doc.audioLanguage = PlayerPreferences.migrated(doc.audioLanguage)
        doc.subtitleLanguage = PlayerPreferences.migrated(doc.subtitleLanguage)
        if doc.subtitleMode == "off" {
            doc.subtitleMode = "always"
            doc.subtitleLanguage = ""
        }
        if let sub = raw["subtitleStyle"] as? [String: Any] {
            doc.subtitleSize = jsonInt(sub, "size") ?? doc.subtitleSize
            doc.subtitleRaise = jsonInt(sub, "raise") ?? doc.subtitleRaise
            doc.subtitleColor = sub["color"] as? String ?? doc.subtitleColor
            doc.subtitleOpacity = jsonInt(sub, "opacity") ?? doc.subtitleOpacity
            doc.subtitleOutline = sub["outline"] as? String ?? doc.subtitleOutline
            doc.subtitleBackground = jsonInt(sub, "background") ?? doc.subtitleBackground
            doc.subtitleFont = sub["font"] as? String ?? doc.subtitleFont
            doc.subtitleFontFromSubtitles = jsonBool(sub, "fontFromSubtitles") ?? doc.subtitleFontFromSubtitles
            doc.subtitleOutlineColor = sub["outlineColor"] as? String ?? doc.subtitleOutlineColor
        }
        // Earlier iOS builds wrote a "shadow" outline and a "System" font the other apps don't know.
        if doc.subtitleOutline == "shadow" { doc.subtitleOutline = "medium" }
        if doc.subtitleFont == "System" || doc.subtitleFont.isEmpty { doc.subtitleFont = "Helvetica Neue" }

        doc.autoPickSource = jsonBool(raw, "autoPickSource") ?? doc.autoPickSource
        doc.sourceSort = raw["sourceSort"] as? String ?? doc.sourceSort
        // Earlier iOS builds wrote their own sort names; the other apps use these.
        doc.sourceSort = ["resolution": "quality", "size_asc": "sizeAsc", "size_desc": "sizeDesc"][doc.sourceSort] ?? doc.sourceSort
        if let autoTags = raw["sourceAutoTags"] as? [String] {
            doc.sourceAutoTags = autoTags
        }
        doc.maxResolution = jsonInt(raw, "maxResolution") ?? doc.maxResolution
        doc.maxMovieSizeGb = jsonDouble(raw, "maxMovieSizeGb") ?? doc.maxMovieSizeGb
        doc.maxEpisodeSizeGb = jsonDouble(raw, "maxEpisodeSizeGb") ?? doc.maxEpisodeSizeGb
        doc.hideCam = jsonBool(raw, "hideCam") ?? doc.hideCam
        doc.preferScreenResolution = jsonBool(raw, "preferScreenResolution") ?? doc.preferScreenResolution
        doc.sourceFiltersHide = jsonBool(raw, "sourceFiltersHide") ?? doc.sourceFiltersHide
        doc.excludeKeywords = raw["excludeKeywords"] as? String ?? doc.excludeKeywords

        doc.animeAudioLanguage = raw["animeAudioLanguage"] as? String ?? doc.animeAudioLanguage
        doc.animeSubtitleLanguage = raw["animeSubtitleLanguage"] as? String ?? doc.animeSubtitleLanguage
        for keyPath in [\PolarSettingsDocument.animeAudioLanguage, \PolarSettingsDocument.animeSubtitleLanguage] {
            let v = doc[keyPath: keyPath]
            doc[keyPath: keyPath] = PlayerPreferences.migrated(v)
        }
        doc.tmdbAnimeCatalogs = jsonBool(raw, "tmdbAnimeCatalogs") ?? doc.tmdbAnimeCatalogs
        doc.animeNo4k = jsonBool(raw, "animeNo4k") ?? doc.animeNo4k

        doc.language = raw["language"] as? String ?? doc.language
        doc.tmdbEnabled = jsonBool(raw, "tmdbEnabled") ?? doc.tmdbEnabled
        doc.ratingsEnabled = jsonBool(raw, "ratingsEnabled") ?? doc.ratingsEnabled
        doc.ratingsOnHero = jsonBool(raw, "ratingsOnHero") ?? doc.ratingsOnHero
        if let rp = raw["ratingsProviders"] as? [String: Any] {
            doc.ratingsImdb = jsonBool(rp, "imdb") ?? doc.ratingsImdb
            doc.ratingsTmdb = jsonBool(rp, "tmdb") ?? doc.ratingsTmdb
            doc.ratingsRottenTomatoes = jsonBool(rp, "rottenTomatoes") ?? doc.ratingsRottenTomatoes
            doc.ratingsMetacritic = jsonBool(rp, "metacritic") ?? doc.ratingsMetacritic
            doc.ratingsTrakt = jsonBool(rp, "trakt") ?? doc.ratingsTrakt
            doc.ratingsLetterboxd = jsonBool(rp, "letterboxd") ?? doc.ratingsLetterboxd
            doc.ratingsAudience = jsonBool(rp, "audience") ?? doc.ratingsAudience
            doc.ratingsMal = jsonBool(rp, "mal") ?? doc.ratingsMal
        }

        doc.displayLanguage = raw["displayLanguage"] as? String ?? doc.displayLanguage
        doc.accentColor = raw["accentColor"] as? String ?? doc.accentColor
        doc.theme = raw["theme"] as? String ?? doc.theme
        doc.colorScheme = raw["colorScheme"] as? String ?? doc.colorScheme
        doc.cardSize = raw["cardSize"] as? String ?? doc.cardSize
        doc.showCardTitles = jsonBool(raw, "showCardTitles") ?? doc.showCardTitles
        doc.showCardDetails = jsonBool(raw, "showCardDetails") ?? doc.showCardDetails
        doc.showCardRatings = jsonBool(raw, "showCardRatings") ?? doc.showCardRatings
        doc.cardRatingPosition = raw["cardRatingPosition"] as? String ?? doc.cardRatingPosition
        doc.ratingColors = jsonBool(raw, "ratingColors") ?? doc.ratingColors
        doc.episodeLayout = raw["episodeLayout"] as? String ?? doc.episodeLayout
        doc.uiFont = raw["uiFont"] as? String ?? doc.uiFont
        doc.reduceMotion = raw["reduceMotion"] as? String ?? doc.reduceMotion
        doc.heroAutoplay = jsonBool(raw, "heroAutoplay") ?? doc.heroAutoplay
        doc.showContinueWatching = jsonBool(raw, "showContinueWatching") ?? doc.showContinueWatching
        doc.hideEpisodeThumbs = jsonBool(raw, "hideEpisodeThumbs") ?? doc.hideEpisodeThumbs
        doc.hideEpisodeDescriptions = jsonBool(raw, "hideEpisodeDescriptions") ?? doc.hideEpisodeDescriptions
        doc.startPage = raw["startPage"] as? String ?? doc.startPage
        doc.trailerAutoplay = jsonBool(raw, "trailerAutoplay") ?? doc.trailerAutoplay
        doc.trailerSound = jsonBool(raw, "trailerSound") ?? doc.trailerSound
        doc.showCalendar = jsonBool(raw, "showCalendar") ?? doc.showCalendar
        return doc
    }

    /// Merges all typed settings into an existing Rust `settingsJson` dictionary so untouched
    /// fields (like secret keys or custom desktop themes) are preserved losslessly.
    public func mergedJSON(
        into existingJSON: String,
        secretOverrides: [String: String?] = [:]
    ) throws -> String {
        var raw: [String: Any] = [:]
        if let data = existingJSON.data(using: .utf8),
           let parsed = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            raw = parsed
        }

        raw["autoplayNext"] = autoplayNext
        raw["autoplayCountdown"] = autoplayCountdown
        raw["stillWatchingAfter"] = stillWatchingAfter
        raw["nextUpTiming"] = nextUpTiming
        raw["autoSkip"] = autoSkip
        raw["autoSkipRecaps"] = autoSkipRecaps
        raw["resumePlayback"] = resumePlayback
        raw["resumeRewind"] = resumeRewind
        raw["watchedThreshold"] = watchedThreshold
        raw["seekStep"] = seekStep
        raw["controlsHideSecs"] = controlsHideSecs
        raw["timeDisplay"] = timeDisplay
        raw["rememberSpeed"] = rememberSpeed
        raw["playbackSpeed"] = playbackSpeed
        raw["seekPreviews"] = seekPreviews

        raw["audioLanguage"] = audioLanguage
        raw["subtitleLanguage"] = subtitleLanguage
        raw["subtitleMode"] = subtitleMode
        var sub = (raw["subtitleStyle"] as? [String: Any]) ?? [:]
        sub["size"] = subtitleSize
        sub["raise"] = subtitleRaise
        sub["color"] = subtitleColor
        sub["opacity"] = subtitleOpacity
        sub["outline"] = subtitleOutline
        sub["outlineColor"] = subtitleOutlineColor
        sub["background"] = subtitleBackground
        sub["font"] = subtitleFont
        sub["fontFromSubtitles"] = subtitleFontFromSubtitles
        raw["subtitleStyle"] = sub

        raw["autoPickSource"] = autoPickSource
        raw["sourceSort"] = sourceSort
        raw["sourceAutoTags"] = sourceAutoTags
        raw["maxResolution"] = maxResolution
        raw["maxMovieSizeGb"] = maxMovieSizeGb
        raw["maxEpisodeSizeGb"] = maxEpisodeSizeGb
        raw["hideCam"] = hideCam
        raw["preferScreenResolution"] = preferScreenResolution
        raw["sourceFiltersHide"] = sourceFiltersHide
        raw["excludeKeywords"] = excludeKeywords

        raw["animeAudioLanguage"] = animeAudioLanguage
        raw["animeSubtitleLanguage"] = animeSubtitleLanguage
        raw["tmdbAnimeCatalogs"] = tmdbAnimeCatalogs
        raw["animeNo4k"] = animeNo4k

        raw["language"] = language
        raw["tmdbEnabled"] = tmdbEnabled
        raw["ratingsEnabled"] = ratingsEnabled
        raw["ratingsOnHero"] = ratingsOnHero
        var rp = (raw["ratingsProviders"] as? [String: Any]) ?? [:]
        rp["imdb"] = ratingsImdb
        rp["tmdb"] = ratingsTmdb
        rp["rottenTomatoes"] = ratingsRottenTomatoes
        rp["metacritic"] = ratingsMetacritic
        rp["trakt"] = ratingsTrakt
        rp["letterboxd"] = ratingsLetterboxd
        rp["audience"] = ratingsAudience
        rp["mal"] = ratingsMal
        raw["ratingsProviders"] = rp

        raw["displayLanguage"] = displayLanguage
        raw["accentColor"] = accentColor
        raw["theme"] = theme
        raw["colorScheme"] = colorScheme
        raw["cardSize"] = cardSize
        raw["showCardTitles"] = showCardTitles
        raw["showCardDetails"] = showCardDetails
        raw["showCardRatings"] = showCardRatings
        raw["cardRatingPosition"] = cardRatingPosition
        raw["ratingColors"] = ratingColors
        raw["episodeLayout"] = episodeLayout
        raw["uiFont"] = uiFont
        raw["reduceMotion"] = reduceMotion
        raw["heroAutoplay"] = heroAutoplay
        raw["showContinueWatching"] = showContinueWatching
        raw["hideEpisodeThumbs"] = hideEpisodeThumbs
        raw["hideEpisodeDescriptions"] = hideEpisodeDescriptions
        raw["startPage"] = startPage
        raw["trailerAutoplay"] = trailerAutoplay
        raw["trailerSound"] = trailerSound
        raw["showCalendar"] = showCalendar

        for (key, value) in secretOverrides {
            if let value, !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                raw[key] = value.trimmingCharacters(in: .whitespacesAndNewlines)
            } else {
                raw[key] = NSNull()
            }
        }

        let data = try JSONSerialization.data(withJSONObject: raw, options: [])
        return String(decoding: data, as: UTF8.self)
    }
}

extension PolarSettingsDocument: Codable {
    private enum CodingKeys: String, CodingKey {
        case autoplayNext, autoplayCountdown, stillWatchingAfter, nextUpTiming
        case autoSkip, autoSkipRecaps, resumePlayback, resumeRewind, watchedThreshold
        case seekStep, controlsHideSecs, timeDisplay, rememberSpeed, playbackSpeed, seekPreviews
        case audioLanguage, subtitleLanguage, subtitleMode, subtitleStyle
        case autoPickSource, sourceSort, sourceAutoTags, maxResolution
        case maxMovieSizeGb, maxEpisodeSizeGb, hideCam, preferScreenResolution
        case sourceFiltersHide, excludeKeywords
        case animeAudioLanguage, animeSubtitleLanguage, tmdbAnimeCatalogs, animeNo4k
        case language, tmdbEnabled, ratingsEnabled, ratingsOnHero, ratingsProviders
        case displayLanguage, accentColor, theme, colorScheme, cardSize
        case showCardTitles, showCardDetails, showCardRatings, cardRatingPosition
        case ratingColors, episodeLayout, uiFont, reduceMotion, heroAutoplay
        case showContinueWatching, hideEpisodeThumbs, hideEpisodeDescriptions
        case startPage, trailerAutoplay, trailerSound, showCalendar
    }

    private enum SubtitleStyleKeys: String, CodingKey {
        case size, raise, color, opacity, outline, outlineColor, background, font, fontFromSubtitles
    }

    private enum RatingsProviderKeys: String, CodingKey {
        case imdb, tmdb, rottenTomatoes, metacritic, trakt, letterboxd, audience, mal
    }

    public init(from decoder: Decoder) throws {
        let defaults = PolarSettingsDocument()
        let c = try decoder.container(keyedBy: CodingKeys.self)

        autoplayNext = try c.decodeIfPresent(Bool.self, forKey: .autoplayNext) ?? defaults.autoplayNext
        autoplayCountdown = try c.decodeIfPresent(Int.self, forKey: .autoplayCountdown) ?? defaults.autoplayCountdown
        stillWatchingAfter = try c.decodeIfPresent(Int.self, forKey: .stillWatchingAfter) ?? defaults.stillWatchingAfter
        nextUpTiming = try c.decodeIfPresent(String.self, forKey: .nextUpTiming) ?? defaults.nextUpTiming
        autoSkip = try c.decodeIfPresent(Bool.self, forKey: .autoSkip) ?? defaults.autoSkip
        autoSkipRecaps = try c.decodeIfPresent(Bool.self, forKey: .autoSkipRecaps) ?? autoSkip
        resumePlayback = try c.decodeIfPresent(Bool.self, forKey: .resumePlayback) ?? defaults.resumePlayback
        resumeRewind = try c.decodeIfPresent(Int.self, forKey: .resumeRewind) ?? defaults.resumeRewind
        watchedThreshold = try c.decodeIfPresent(Int.self, forKey: .watchedThreshold) ?? defaults.watchedThreshold
        seekStep = try c.decodeIfPresent(Int.self, forKey: .seekStep) ?? defaults.seekStep
        controlsHideSecs = try c.decodeIfPresent(Int.self, forKey: .controlsHideSecs) ?? defaults.controlsHideSecs
        let decodedTimeDisplay = try c.decodeIfPresent(String.self, forKey: .timeDisplay) ?? defaults.timeDisplay
        timeDisplay = decodedTimeDisplay == "total" ? "elapsed" : decodedTimeDisplay
        rememberSpeed = try c.decodeIfPresent(Bool.self, forKey: .rememberSpeed) ?? defaults.rememberSpeed
        playbackSpeed = try c.decodeIfPresent(Double.self, forKey: .playbackSpeed) ?? defaults.playbackSpeed
        seekPreviews = try c.decodeIfPresent(Bool.self, forKey: .seekPreviews) ?? defaults.seekPreviews

        audioLanguage = PlayerPreferences.migrated(
            try c.decodeIfPresent(String.self, forKey: .audioLanguage) ?? defaults.audioLanguage
        )
        var decodedSubLang = PlayerPreferences.migrated(
            try c.decodeIfPresent(String.self, forKey: .subtitleLanguage) ?? defaults.subtitleLanguage
        )
        var decodedSubMode = try c.decodeIfPresent(String.self, forKey: .subtitleMode) ?? defaults.subtitleMode
        if decodedSubMode == "off" {
            decodedSubMode = "always"
            decodedSubLang = ""
        }
        subtitleLanguage = decodedSubLang
        subtitleMode = decodedSubMode

        if c.contains(.subtitleStyle),
           let sub = try? c.nestedContainer(keyedBy: SubtitleStyleKeys.self, forKey: .subtitleStyle) {
            subtitleSize = try sub.decodeIfPresent(Int.self, forKey: .size) ?? defaults.subtitleSize
            subtitleRaise = try sub.decodeIfPresent(Int.self, forKey: .raise) ?? defaults.subtitleRaise
            subtitleColor = try sub.decodeIfPresent(String.self, forKey: .color) ?? defaults.subtitleColor
            subtitleOpacity = try sub.decodeIfPresent(Int.self, forKey: .opacity) ?? defaults.subtitleOpacity
            let rawOutline = try sub.decodeIfPresent(String.self, forKey: .outline) ?? defaults.subtitleOutline
            subtitleOutline = rawOutline == "shadow" ? "medium" : rawOutline
            subtitleOutlineColor = try sub.decodeIfPresent(String.self, forKey: .outlineColor) ?? defaults.subtitleOutlineColor
            subtitleBackground = try sub.decodeIfPresent(Int.self, forKey: .background) ?? defaults.subtitleBackground
            let rawFont = try sub.decodeIfPresent(String.self, forKey: .font) ?? defaults.subtitleFont
            subtitleFont = (rawFont == "System" || rawFont.isEmpty) ? "Helvetica Neue" : rawFont
            subtitleFontFromSubtitles = try sub.decodeIfPresent(Bool.self, forKey: .fontFromSubtitles) ?? defaults.subtitleFontFromSubtitles
        }

        autoPickSource = try c.decodeIfPresent(Bool.self, forKey: .autoPickSource) ?? defaults.autoPickSource
        let rawSort = try c.decodeIfPresent(String.self, forKey: .sourceSort) ?? defaults.sourceSort
        sourceSort = ["resolution": "quality", "size_asc": "sizeAsc", "size_desc": "sizeDesc"][rawSort] ?? rawSort
        sourceAutoTags = try c.decodeIfPresent([String].self, forKey: .sourceAutoTags) ?? defaults.sourceAutoTags
        maxResolution = try c.decodeIfPresent(Int.self, forKey: .maxResolution) ?? defaults.maxResolution
        maxMovieSizeGb = try c.decodeIfPresent(Double.self, forKey: .maxMovieSizeGb) ?? defaults.maxMovieSizeGb
        maxEpisodeSizeGb = try c.decodeIfPresent(Double.self, forKey: .maxEpisodeSizeGb) ?? defaults.maxEpisodeSizeGb
        hideCam = try c.decodeIfPresent(Bool.self, forKey: .hideCam) ?? defaults.hideCam
        preferScreenResolution = try c.decodeIfPresent(Bool.self, forKey: .preferScreenResolution) ?? defaults.preferScreenResolution
        sourceFiltersHide = try c.decodeIfPresent(Bool.self, forKey: .sourceFiltersHide) ?? defaults.sourceFiltersHide
        excludeKeywords = try c.decodeIfPresent(String.self, forKey: .excludeKeywords) ?? defaults.excludeKeywords

        animeAudioLanguage = PlayerPreferences.migrated(
            try c.decodeIfPresent(String.self, forKey: .animeAudioLanguage) ?? defaults.animeAudioLanguage
        )
        animeSubtitleLanguage = PlayerPreferences.migrated(
            try c.decodeIfPresent(String.self, forKey: .animeSubtitleLanguage) ?? defaults.animeSubtitleLanguage
        )
        tmdbAnimeCatalogs = try c.decodeIfPresent(Bool.self, forKey: .tmdbAnimeCatalogs) ?? defaults.tmdbAnimeCatalogs
        animeNo4k = try c.decodeIfPresent(Bool.self, forKey: .animeNo4k) ?? defaults.animeNo4k

        language = try c.decodeIfPresent(String.self, forKey: .language) ?? defaults.language
        tmdbEnabled = try c.decodeIfPresent(Bool.self, forKey: .tmdbEnabled) ?? defaults.tmdbEnabled
        ratingsEnabled = try c.decodeIfPresent(Bool.self, forKey: .ratingsEnabled) ?? defaults.ratingsEnabled
        ratingsOnHero = try c.decodeIfPresent(Bool.self, forKey: .ratingsOnHero) ?? defaults.ratingsOnHero
        if c.contains(.ratingsProviders),
           let rp = try? c.nestedContainer(keyedBy: RatingsProviderKeys.self, forKey: .ratingsProviders) {
            ratingsImdb = try rp.decodeIfPresent(Bool.self, forKey: .imdb) ?? defaults.ratingsImdb
            ratingsTmdb = try rp.decodeIfPresent(Bool.self, forKey: .tmdb) ?? defaults.ratingsTmdb
            ratingsRottenTomatoes = try rp.decodeIfPresent(Bool.self, forKey: .rottenTomatoes) ?? defaults.ratingsRottenTomatoes
            ratingsMetacritic = try rp.decodeIfPresent(Bool.self, forKey: .metacritic) ?? defaults.ratingsMetacritic
            ratingsTrakt = try rp.decodeIfPresent(Bool.self, forKey: .trakt) ?? defaults.ratingsTrakt
            ratingsLetterboxd = try rp.decodeIfPresent(Bool.self, forKey: .letterboxd) ?? defaults.ratingsLetterboxd
            ratingsAudience = try rp.decodeIfPresent(Bool.self, forKey: .audience) ?? defaults.ratingsAudience
            ratingsMal = try rp.decodeIfPresent(Bool.self, forKey: .mal) ?? defaults.ratingsMal
        }

        displayLanguage = try c.decodeIfPresent(String.self, forKey: .displayLanguage) ?? ""
        accentColor = try c.decodeIfPresent(String.self, forKey: .accentColor) ?? defaults.accentColor
        theme = try c.decodeIfPresent(String.self, forKey: .theme) ?? defaults.theme
        colorScheme = try c.decodeIfPresent(String.self, forKey: .colorScheme) ?? defaults.colorScheme
        cardSize = try c.decodeIfPresent(String.self, forKey: .cardSize) ?? defaults.cardSize
        showCardTitles = try c.decodeIfPresent(Bool.self, forKey: .showCardTitles) ?? defaults.showCardTitles
        showCardDetails = try c.decodeIfPresent(Bool.self, forKey: .showCardDetails) ?? defaults.showCardDetails
        showCardRatings = try c.decodeIfPresent(Bool.self, forKey: .showCardRatings) ?? defaults.showCardRatings
        cardRatingPosition = try c.decodeIfPresent(String.self, forKey: .cardRatingPosition) ?? defaults.cardRatingPosition
        ratingColors = try c.decodeIfPresent(Bool.self, forKey: .ratingColors) ?? defaults.ratingColors
        episodeLayout = try c.decodeIfPresent(String.self, forKey: .episodeLayout) ?? defaults.episodeLayout
        uiFont = try c.decodeIfPresent(String.self, forKey: .uiFont) ?? defaults.uiFont
        reduceMotion = try c.decodeIfPresent(String.self, forKey: .reduceMotion) ?? defaults.reduceMotion
        heroAutoplay = try c.decodeIfPresent(Bool.self, forKey: .heroAutoplay) ?? defaults.heroAutoplay
        showContinueWatching = try c.decodeIfPresent(Bool.self, forKey: .showContinueWatching) ?? defaults.showContinueWatching
        hideEpisodeThumbs = try c.decodeIfPresent(Bool.self, forKey: .hideEpisodeThumbs) ?? defaults.hideEpisodeThumbs
        hideEpisodeDescriptions = try c.decodeIfPresent(Bool.self, forKey: .hideEpisodeDescriptions) ?? defaults.hideEpisodeDescriptions
        startPage = try c.decodeIfPresent(String.self, forKey: .startPage) ?? defaults.startPage
        trailerAutoplay = try c.decodeIfPresent(Bool.self, forKey: .trailerAutoplay) ?? defaults.trailerAutoplay
        trailerSound = try c.decodeIfPresent(Bool.self, forKey: .trailerSound) ?? defaults.trailerSound
        showCalendar = try c.decodeIfPresent(Bool.self, forKey: .showCalendar) ?? defaults.showCalendar
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(autoplayNext, forKey: .autoplayNext)
        try c.encode(autoplayCountdown, forKey: .autoplayCountdown)
        try c.encode(stillWatchingAfter, forKey: .stillWatchingAfter)
        try c.encode(nextUpTiming, forKey: .nextUpTiming)
        try c.encode(autoSkip, forKey: .autoSkip)
        try c.encode(autoSkipRecaps, forKey: .autoSkipRecaps)
        try c.encode(resumePlayback, forKey: .resumePlayback)
        try c.encode(resumeRewind, forKey: .resumeRewind)
        try c.encode(watchedThreshold, forKey: .watchedThreshold)
        try c.encode(seekStep, forKey: .seekStep)
        try c.encode(controlsHideSecs, forKey: .controlsHideSecs)
        try c.encode(timeDisplay, forKey: .timeDisplay)
        try c.encode(rememberSpeed, forKey: .rememberSpeed)
        try c.encode(playbackSpeed, forKey: .playbackSpeed)
        try c.encode(seekPreviews, forKey: .seekPreviews)

        try c.encode(audioLanguage, forKey: .audioLanguage)
        try c.encode(subtitleLanguage, forKey: .subtitleLanguage)
        try c.encode(subtitleMode, forKey: .subtitleMode)
        var sub = c.nestedContainer(keyedBy: SubtitleStyleKeys.self, forKey: .subtitleStyle)
        try sub.encode(subtitleSize, forKey: .size)
        try sub.encode(subtitleRaise, forKey: .raise)
        try sub.encode(subtitleColor, forKey: .color)
        try sub.encode(subtitleOpacity, forKey: .opacity)
        try sub.encode(subtitleOutline, forKey: .outline)
        try sub.encode(subtitleOutlineColor, forKey: .outlineColor)
        try sub.encode(subtitleBackground, forKey: .background)
        try sub.encode(subtitleFont, forKey: .font)
        try sub.encode(subtitleFontFromSubtitles, forKey: .fontFromSubtitles)

        try c.encode(autoPickSource, forKey: .autoPickSource)
        try c.encode(sourceSort, forKey: .sourceSort)
        try c.encode(sourceAutoTags, forKey: .sourceAutoTags)
        try c.encode(maxResolution, forKey: .maxResolution)
        try c.encode(maxMovieSizeGb, forKey: .maxMovieSizeGb)
        try c.encode(maxEpisodeSizeGb, forKey: .maxEpisodeSizeGb)
        try c.encode(hideCam, forKey: .hideCam)
        try c.encode(preferScreenResolution, forKey: .preferScreenResolution)
        try c.encode(sourceFiltersHide, forKey: .sourceFiltersHide)
        try c.encode(excludeKeywords, forKey: .excludeKeywords)

        try c.encode(animeAudioLanguage, forKey: .animeAudioLanguage)
        try c.encode(animeSubtitleLanguage, forKey: .animeSubtitleLanguage)
        try c.encode(tmdbAnimeCatalogs, forKey: .tmdbAnimeCatalogs)
        try c.encode(animeNo4k, forKey: .animeNo4k)

        try c.encode(language, forKey: .language)
        try c.encode(tmdbEnabled, forKey: .tmdbEnabled)
        try c.encode(ratingsEnabled, forKey: .ratingsEnabled)
        try c.encode(ratingsOnHero, forKey: .ratingsOnHero)
        var rp = c.nestedContainer(keyedBy: RatingsProviderKeys.self, forKey: .ratingsProviders)
        try rp.encode(ratingsImdb, forKey: .imdb)
        try rp.encode(ratingsTmdb, forKey: .tmdb)
        try rp.encode(ratingsRottenTomatoes, forKey: .rottenTomatoes)
        try rp.encode(ratingsMetacritic, forKey: .metacritic)
        try rp.encode(ratingsTrakt, forKey: .trakt)
        try rp.encode(ratingsLetterboxd, forKey: .letterboxd)
        try rp.encode(ratingsAudience, forKey: .audience)
        try rp.encode(ratingsMal, forKey: .mal)

        try c.encode(displayLanguage, forKey: .displayLanguage)
        try c.encode(accentColor, forKey: .accentColor)
        try c.encode(theme, forKey: .theme)
        try c.encode(colorScheme, forKey: .colorScheme)
        try c.encode(cardSize, forKey: .cardSize)
        try c.encode(showCardTitles, forKey: .showCardTitles)
        try c.encode(showCardDetails, forKey: .showCardDetails)
        try c.encode(showCardRatings, forKey: .showCardRatings)
        try c.encode(cardRatingPosition, forKey: .cardRatingPosition)
        try c.encode(ratingColors, forKey: .ratingColors)
        try c.encode(episodeLayout, forKey: .episodeLayout)
        try c.encode(uiFont, forKey: .uiFont)
        try c.encode(reduceMotion, forKey: .reduceMotion)
        try c.encode(heroAutoplay, forKey: .heroAutoplay)
        try c.encode(showContinueWatching, forKey: .showContinueWatching)
        try c.encode(hideEpisodeThumbs, forKey: .hideEpisodeThumbs)
        try c.encode(hideEpisodeDescriptions, forKey: .hideEpisodeDescriptions)
        try c.encode(startPage, forKey: .startPage)
        try c.encode(trailerAutoplay, forKey: .trailerAutoplay)
        try c.encode(trailerSound, forKey: .trailerSound)
        try c.encode(showCalendar, forKey: .showCalendar)
    }
}
