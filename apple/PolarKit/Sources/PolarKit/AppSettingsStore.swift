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
    public var accentColor: String = "#7C6BFF"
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

    public var resolvedAccentColor: Color {
        Color(polarHex: accentColor)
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
