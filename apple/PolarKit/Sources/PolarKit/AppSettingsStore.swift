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
    public var colorScheme: String = "dark"
    public var cardSize: String = "medium"
    public var showCardTitles: Bool = true
    public var showCardDetails: Bool = true
    public var showCardRatings: Bool = true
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

    public static func from(jsonString: String) -> PolarSettingsDocument {
        guard let data = jsonString.data(using: .utf8),
              let raw = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return PolarSettingsDocument()
        }
        var doc = PolarSettingsDocument()
        doc.autoplayNext = raw["autoplayNext"] as? Bool ?? doc.autoplayNext
        doc.autoplayCountdown = raw["autoplayCountdown"] as? Int ?? doc.autoplayCountdown
        doc.stillWatchingAfter = raw["stillWatchingAfter"] as? Int ?? doc.stillWatchingAfter
        doc.nextUpTiming = raw["nextUpTiming"] as? String ?? doc.nextUpTiming
        doc.autoSkip = raw["autoSkip"] as? Bool ?? doc.autoSkip
        doc.autoSkipRecaps = raw["autoSkipRecaps"] as? Bool ?? doc.autoSkipRecaps
        doc.resumePlayback = raw["resumePlayback"] as? Bool ?? doc.resumePlayback
        doc.resumeRewind = raw["resumeRewind"] as? Int ?? doc.resumeRewind
        doc.watchedThreshold = raw["watchedThreshold"] as? Int ?? doc.watchedThreshold
        doc.seekStep = raw["seekStep"] as? Int ?? doc.seekStep
        doc.controlsHideSecs = raw["controlsHideSecs"] as? Int ?? doc.controlsHideSecs
        doc.timeDisplay = raw["timeDisplay"] as? String ?? doc.timeDisplay
        if doc.timeDisplay == "total" { doc.timeDisplay = "elapsed" }
        doc.rememberSpeed = raw["rememberSpeed"] as? Bool ?? doc.rememberSpeed
        doc.playbackSpeed = (raw["playbackSpeed"] as? NSNumber)?.doubleValue ?? doc.playbackSpeed
        doc.seekPreviews = raw["seekPreviews"] as? Bool ?? doc.seekPreviews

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
            doc.subtitleSize = sub["size"] as? Int ?? doc.subtitleSize
            doc.subtitleRaise = sub["raise"] as? Int ?? doc.subtitleRaise
            doc.subtitleColor = sub["color"] as? String ?? doc.subtitleColor
            doc.subtitleOpacity = sub["opacity"] as? Int ?? doc.subtitleOpacity
            doc.subtitleOutline = sub["outline"] as? String ?? doc.subtitleOutline
            doc.subtitleBackground = sub["background"] as? Int ?? doc.subtitleBackground
            doc.subtitleFont = sub["font"] as? String ?? doc.subtitleFont
            doc.subtitleFontFromSubtitles = sub["fontFromSubtitles"] as? Bool ?? doc.subtitleFontFromSubtitles
            doc.subtitleOutlineColor = sub["outlineColor"] as? String ?? doc.subtitleOutlineColor
        }
        // Earlier iOS builds wrote a "shadow" outline and a "System" font the other apps don't know.
        if doc.subtitleOutline == "shadow" { doc.subtitleOutline = "medium" }
        if doc.subtitleFont == "System" || doc.subtitleFont.isEmpty { doc.subtitleFont = "Helvetica Neue" }

        doc.autoPickSource = raw["autoPickSource"] as? Bool ?? doc.autoPickSource
        doc.sourceSort = raw["sourceSort"] as? String ?? doc.sourceSort
        // Earlier iOS builds wrote their own sort names; the other apps use these.
        doc.sourceSort = ["resolution": "quality", "size_asc": "sizeAsc", "size_desc": "sizeDesc"][doc.sourceSort] ?? doc.sourceSort
        doc.maxResolution = raw["maxResolution"] as? Int ?? doc.maxResolution
        doc.maxMovieSizeGb = (raw["maxMovieSizeGb"] as? NSNumber)?.doubleValue ?? doc.maxMovieSizeGb
        doc.maxEpisodeSizeGb = (raw["maxEpisodeSizeGb"] as? NSNumber)?.doubleValue ?? doc.maxEpisodeSizeGb
        doc.hideCam = raw["hideCam"] as? Bool ?? doc.hideCam
        doc.preferScreenResolution = raw["preferScreenResolution"] as? Bool ?? doc.preferScreenResolution
        doc.sourceFiltersHide = raw["sourceFiltersHide"] as? Bool ?? doc.sourceFiltersHide
        doc.excludeKeywords = raw["excludeKeywords"] as? String ?? doc.excludeKeywords

        doc.animeAudioLanguage = raw["animeAudioLanguage"] as? String ?? doc.animeAudioLanguage
        doc.animeSubtitleLanguage = raw["animeSubtitleLanguage"] as? String ?? doc.animeSubtitleLanguage
        for keyPath in [\PolarSettingsDocument.animeAudioLanguage, \PolarSettingsDocument.animeSubtitleLanguage] {
            let v = doc[keyPath: keyPath]
            doc[keyPath: keyPath] = PlayerPreferences.migrated(v)
        }
        doc.tmdbAnimeCatalogs = raw["tmdbAnimeCatalogs"] as? Bool ?? doc.tmdbAnimeCatalogs

        doc.language = raw["language"] as? String ?? doc.language
        doc.tmdbEnabled = raw["tmdbEnabled"] as? Bool ?? doc.tmdbEnabled
        doc.ratingsEnabled = raw["ratingsEnabled"] as? Bool ?? doc.ratingsEnabled
        doc.ratingsOnHero = raw["ratingsOnHero"] as? Bool ?? doc.ratingsOnHero
        if let rp = raw["ratingsProviders"] as? [String: Any] {
            doc.ratingsImdb = rp["imdb"] as? Bool ?? doc.ratingsImdb
            doc.ratingsTmdb = rp["tmdb"] as? Bool ?? doc.ratingsTmdb
            doc.ratingsRottenTomatoes = rp["rottenTomatoes"] as? Bool ?? doc.ratingsRottenTomatoes
            doc.ratingsMetacritic = rp["metacritic"] as? Bool ?? doc.ratingsMetacritic
            doc.ratingsTrakt = rp["trakt"] as? Bool ?? doc.ratingsTrakt
            doc.ratingsLetterboxd = rp["letterboxd"] as? Bool ?? doc.ratingsLetterboxd
            doc.ratingsAudience = rp["audience"] as? Bool ?? doc.ratingsAudience
            doc.ratingsMal = rp["mal"] as? Bool ?? doc.ratingsMal
        }

        doc.accentColor = raw["accentColor"] as? String ?? doc.accentColor
        doc.colorScheme = raw["colorScheme"] as? String ?? doc.colorScheme
        doc.cardSize = raw["cardSize"] as? String ?? doc.cardSize
        doc.showCardTitles = raw["showCardTitles"] as? Bool ?? doc.showCardTitles
        doc.showCardDetails = raw["showCardDetails"] as? Bool ?? doc.showCardDetails
        doc.showCardRatings = raw["showCardRatings"] as? Bool ?? doc.showCardRatings
        doc.ratingColors = raw["ratingColors"] as? Bool ?? doc.ratingColors
        doc.episodeLayout = raw["episodeLayout"] as? String ?? doc.episodeLayout
        doc.uiFont = raw["uiFont"] as? String ?? doc.uiFont
        doc.reduceMotion = raw["reduceMotion"] as? String ?? doc.reduceMotion
        doc.heroAutoplay = raw["heroAutoplay"] as? Bool ?? doc.heroAutoplay
        doc.showContinueWatching = raw["showContinueWatching"] as? Bool ?? doc.showContinueWatching
        doc.hideEpisodeThumbs = raw["hideEpisodeThumbs"] as? Bool ?? doc.hideEpisodeThumbs
        doc.hideEpisodeDescriptions = raw["hideEpisodeDescriptions"] as? Bool ?? doc.hideEpisodeDescriptions
        doc.startPage = raw["startPage"] as? String ?? doc.startPage
        doc.trailerAutoplay = raw["trailerAutoplay"] as? Bool ?? doc.trailerAutoplay
        doc.trailerSound = raw["trailerSound"] as? Bool ?? doc.trailerSound
        doc.showCalendar = raw["showCalendar"] as? Bool ?? doc.showCalendar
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
        raw["ratingsProviders"] = [
            "imdb": ratingsImdb,
            "tmdb": ratingsTmdb,
            "rottenTomatoes": ratingsRottenTomatoes,
            "metacritic": ratingsMetacritic,
            "trakt": ratingsTrakt,
            "letterboxd": ratingsLetterboxd,
            "audience": ratingsAudience,
            "mal": ratingsMal,
        ]

        raw["accentColor"] = accentColor
        raw["colorScheme"] = colorScheme
        raw["cardSize"] = cardSize
        raw["showCardTitles"] = showCardTitles
        raw["showCardDetails"] = showCardDetails
        raw["showCardRatings"] = showCardRatings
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
