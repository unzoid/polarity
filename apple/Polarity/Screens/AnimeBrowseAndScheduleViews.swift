import PolarKit
import SwiftUI

// MARK: - Shared Anime Catalog Helpers

enum AnimeSeasonOption: String, CaseIterable, Identifiable, Hashable {
    case winter = "WINTER"
    case spring = "SPRING"
    case summer = "SUMMER"
    case fall = "FALL"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .winter: PolarL10n.string("apple_library.animeSeasonWinter", defaultValue: "Winter")
        case .spring: PolarL10n.string("apple_library.animeSeasonSpring", defaultValue: "Spring")
        case .summer: PolarL10n.string("apple_library.animeSeasonSummer", defaultValue: "Summer")
        case .fall: PolarL10n.string("apple_library.animeSeasonFall", defaultValue: "Fall")
        }
    }

    var systemImage: String {
        switch self {
        case .winter: "snowflake"
        case .spring: "leaf"
        case .summer: "sun.max"
        case .fall: "wind"
        }
    }

    static var gregorianCalendar: Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = .current
        return cal
    }

    /// Matches `crates/anime/src/catalog.rs::current_anime_season` using Gregorian years/months for AniList.
    static func current(date: Date = .now, calendar: Calendar = gregorianCalendar) -> (season: AnimeSeasonOption, year: Int) {
        let cal: Calendar
        if calendar.identifier == .gregorian {
            cal = calendar
        } else {
            var g = Calendar(identifier: .gregorian)
            g.timeZone = calendar.timeZone
            cal = g
        }
        let year = cal.component(.year, from: date)
        let month = cal.component(.month, from: date)
        let season: AnimeSeasonOption = switch month {
        case 1...3: .winter
        case 4...6: .spring
        case 7...9: .summer
        default: .fall
        }
        return (season, year)
    }

    static func next(from season: AnimeSeasonOption, year: Int) -> (season: AnimeSeasonOption, year: Int) {
        switch season {
        case .winter: (.spring, year)
        case .spring: (.summer, year)
        case .summer: (.fall, year)
        case .fall: (.winter, year + 1)
        }
    }

    static func previous(from season: AnimeSeasonOption, year: Int) -> (season: AnimeSeasonOption, year: Int) {
        switch season {
        case .winter: (.fall, year - 1)
        case .spring: (.winter, year)
        case .summer: (.spring, year)
        case .fall: (.summer, year)
        }
    }
}

@MainActor
enum AnimeCatalogHelpers {
    /// `@AppStorage` key matching desktop `matureContent` preference (`"show"`, `"blur"`, `"hide"`).
    static let matureContentStorageKey = "polarity.prefs.matureContent"

    static var matureModes: [(id: String, label: String)] {
        [
            ("show", PolarL10n.string("apple_library.animeMatureShow", defaultValue: "Show")),
            ("blur", PolarL10n.string("apple_library.animeMatureBlur", defaultValue: "Blur 18+")),
            ("hide", PolarL10n.string("apple_library.animeMatureHide", defaultValue: "Hide 18+")),
        ]
    }

    /// Complete AniList genre list matching `src/lib/anime/anilist.ts::ANIME_GENRES` (canonical English API slugs).
    static let genres: [String] = [
        "Action",
        "Adventure",
        "Comedy",
        "Drama",
        "Fantasy",
        "Horror",
        "Mahou Shoujo",
        "Mecha",
        "Music",
        "Mystery",
        "Psychological",
        "Romance",
        "Sci-Fi",
        "Slice of Life",
        "Sports",
        "Supernatural",
        "Thriller",
    ]

    /// Complete AniList theme/tag list matching `src/lib/anime/anilist.ts::ANIME_TAGS` (canonical English API slugs).
    static let tags: [String] = [
        "Isekai",
        "Shounen",
        "Seinen",
        "Shoujo",
        "Josei",
        "Iyashikei",
        "Super Power",
        "Martial Arts",
        "Military",
        "School",
        "Reincarnation",
        "Time Loop",
        "Vampire",
        "Cyberpunk",
        "Historical",
        "Survival",
        "Idol",
    ]

    /// Localized display label for an AniList canonical genre slug (falls back to `raw` if custom/unknown).
    static func genreLabel(_ raw: String) -> String {
        switch raw {
        case "Action": PolarL10n.string("apple_library.animeGenreAction", defaultValue: "Action")
        case "Adventure": PolarL10n.string("apple_library.animeGenreAdventure", defaultValue: "Adventure")
        case "Comedy": PolarL10n.string("apple_library.animeGenreComedy", defaultValue: "Comedy")
        case "Drama": PolarL10n.string("apple_library.animeGenreDrama", defaultValue: "Drama")
        case "Fantasy": PolarL10n.string("apple_library.animeGenreFantasy", defaultValue: "Fantasy")
        case "Horror": PolarL10n.string("apple_library.animeGenreHorror", defaultValue: "Horror")
        case "Mahou Shoujo": PolarL10n.string("apple_library.animeGenreMahouShoujo", defaultValue: "Mahou Shoujo")
        case "Mecha": PolarL10n.string("apple_library.animeGenreMecha", defaultValue: "Mecha")
        case "Music": PolarL10n.string("apple_library.animeGenreMusic", defaultValue: "Music")
        case "Mystery": PolarL10n.string("apple_library.animeGenreMystery", defaultValue: "Mystery")
        case "Psychological": PolarL10n.string("apple_library.animeGenrePsychological", defaultValue: "Psychological")
        case "Romance": PolarL10n.string("apple_library.animeGenreRomance", defaultValue: "Romance")
        case "Sci-Fi": PolarL10n.string("apple_library.animeGenreSciFi", defaultValue: "Sci-Fi")
        case "Slice of Life": PolarL10n.string("apple_library.animeGenreSliceOfLife", defaultValue: "Slice of Life")
        case "Sports": PolarL10n.string("apple_library.animeGenreSports", defaultValue: "Sports")
        case "Supernatural": PolarL10n.string("apple_library.animeGenreSupernatural", defaultValue: "Supernatural")
        case "Thriller": PolarL10n.string("apple_library.animeGenreThriller", defaultValue: "Thriller")
        default: raw
        }
    }

    /// Localized display label for an AniList canonical theme/tag slug (falls back to `raw` if custom/unknown).
    static func tagLabel(_ raw: String) -> String {
        switch raw {
        case "Isekai": PolarL10n.string("apple_library.animeTagIsekai", defaultValue: "Isekai")
        case "Shounen": PolarL10n.string("apple_library.animeTagShounen", defaultValue: "Shounen")
        case "Seinen": PolarL10n.string("apple_library.animeTagSeinen", defaultValue: "Seinen")
        case "Shoujo": PolarL10n.string("apple_library.animeTagShoujo", defaultValue: "Shoujo")
        case "Josei": PolarL10n.string("apple_library.animeTagJosei", defaultValue: "Josei")
        case "Iyashikei": PolarL10n.string("apple_library.animeTagIyashikei", defaultValue: "Iyashikei")
        case "Super Power": PolarL10n.string("apple_library.animeTagSuperPower", defaultValue: "Super Power")
        case "Martial Arts": PolarL10n.string("apple_library.animeTagMartialArts", defaultValue: "Martial Arts")
        case "Military": PolarL10n.string("apple_library.animeTagMilitary", defaultValue: "Military")
        case "School": PolarL10n.string("apple_library.animeTagSchool", defaultValue: "School")
        case "Reincarnation": PolarL10n.string("apple_library.animeTagReincarnation", defaultValue: "Reincarnation")
        case "Time Loop": PolarL10n.string("apple_library.animeTagTimeLoop", defaultValue: "Time Loop")
        case "Vampire": PolarL10n.string("apple_library.animeTagVampire", defaultValue: "Vampire")
        case "Cyberpunk": PolarL10n.string("apple_library.animeTagCyberpunk", defaultValue: "Cyberpunk")
        case "Historical": PolarL10n.string("apple_library.animeTagHistorical", defaultValue: "Historical")
        case "Survival": PolarL10n.string("apple_library.animeTagSurvival", defaultValue: "Survival")
        case "Idol": PolarL10n.string("apple_library.animeTagIdol", defaultValue: "Idol")
        default: raw
        }
    }

    /// Localizes standard `"Season N"` labels coming from Rust while preserving named cour/arc subtitles verbatim.
    static func localizedSeasonLabel(_ raw: String?) -> String? {
        guard let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        let prefix = "Season "
        if trimmed.hasPrefix(prefix), let num = Int(trimmed.dropFirst(prefix.count)), num > 0 {
            return L10n.Media.seasonNumber(season: num)
        }
        return trimmed
    }

    static var formats: [(id: String, label: String)] {
        [
            ("", PolarL10n.string("apple_library.animeFormatAll", defaultValue: "All Formats")),
            ("TV", PolarL10n.string("apple_library.animeFormatTVSeries", defaultValue: "TV Series")),
            ("MOVIE", L10n.Media.movie),
            ("ONA", PolarL10n.string("apple_library.animeFormatONA", defaultValue: "ONA")),
            ("OVA", PolarL10n.string("apple_library.animeFormatOVA", defaultValue: "OVA")),
            ("SPECIAL", PolarL10n.string("apple_library.animeFormatSpecial", defaultValue: "Special")),
            ("TV_SHORT", PolarL10n.string("apple_library.animeFormatTVShort", defaultValue: "TV Short")),
        ]
    }

    static var statuses: [(id: String, label: String)] {
        [
            ("", PolarL10n.string("apple_library.animeStatusAny", defaultValue: "Any Status")),
            ("RELEASING", PolarL10n.string("apple_library.animeStatusAiring", defaultValue: "Airing")),
            ("FINISHED", PolarL10n.string("apple_library.animeStatusFinished", defaultValue: "Finished")),
            ("NOT_YET_RELEASED", L10n.Anime.upcoming),
            ("HIATUS", PolarL10n.string("apple_library.animeStatusOnHiatus", defaultValue: "On Hiatus")),
            ("CANCELLED", PolarL10n.string("apple_library.animeStatusCancelled", defaultValue: "Cancelled")),
        ]
    }

    static var sorts: [(id: String, label: String)] {
        [
            ("POPULARITY_DESC", PolarL10n.string("apple_library.animeSortMostPopular", defaultValue: "Most Popular")),
            ("TRENDING_DESC", L10n.Browse.trending),
            ("SCORE_DESC", PolarL10n.string("apple_library.animeSortHighestRated", defaultValue: "Highest Rated")),
            ("START_DATE_DESC", PolarL10n.string("apple_library.animeSortNewest", defaultValue: "Newest")),
            ("TITLE_ROMAJI", PolarL10n.string("apple_library.sortTitleAsc", defaultValue: "Title A–Z")),
        ]
    }

    nonisolated static let weekdayNames: [String] = [
        "sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday",
    ]

    static var archiveYears: [Int] {
        archiveYears(for: .now)
    }

    /// Always computes Gregorian years for AniList and clamps the upper bound to `>= 1970`
    /// so non-Gregorian device calendars (Japanese/ROC/Islamic) never trap on `1970...maxYear`.
    nonisolated static func archiveYears(for date: Date, calendar: Calendar = AnimeSeasonOption.gregorianCalendar) -> [Int] {
        var gregorian = Calendar(identifier: .gregorian)
        gregorian.timeZone = calendar.timeZone
        let maxYear = gregorian.component(.year, from: date) + 1
        return clampedArchiveYears(maxYear: maxYear)
    }

    nonisolated static func clampedArchiveYears(maxYear: Int) -> [Int] {
        let upper = max(1970, maxYear)
        return Array((1970...upper).reversed())
    }

    /// Locale-aware local clock time (`8:30 PM` / `20:30` according to `PolarL10n.shared.locale` & timezone).
    static func localClockTime(unixSeconds: UInt64) -> String {
        let date = Date(timeIntervalSince1970: TimeInterval(unixSeconds))
        var style = Date.FormatStyle(date: .omitted, time: .shortened, locale: PolarL10n.shared.locale)
        style.timeZone = .current
        return date.formatted(style)
    }

    static func shortMonthDay(for date: Date) -> String {
        var style = Date.FormatStyle(locale: PolarL10n.shared.locale)
            .month(.abbreviated)
            .day()
        style.timeZone = .current
        return date.formatted(style)
    }

    static func shortWeekday(for date: Date) -> String {
        var style = Date.FormatStyle(locale: PolarL10n.shared.locale)
            .weekday(.abbreviated)
        style.timeZone = .current
        return date.formatted(style)
    }

    static func fullDayHeading(for date: Date, dayOffset: Int) -> String {
        switch dayOffset {
        case 0:
            return PolarL10n.format(
                "apple_library.animeScheduleTodayHeading",
                defaultValue: "Today · %1$@",
                shortMonthDay(for: date)
            )
        case 1:
            return PolarL10n.format(
                "apple_library.animeScheduleTomorrowHeading",
                defaultValue: "Tomorrow · %1$@",
                shortMonthDay(for: date)
            )
        default:
            var style = Date.FormatStyle(locale: PolarL10n.shared.locale)
                .weekday(.wide)
                .month(.abbreviated)
                .day()
            style.timeZone = .current
            return date.formatted(style)
        }
    }

    /// Lowercase weekday string expected by `PolarClient.animeSchedule(day:)` (`"sunday"`..`"saturday"`).
    static func weekdayKey(for date: Date = .now) -> String {
        let idx = max(1, min(7, Calendar.current.component(.weekday, from: date))) - 1
        return weekdayNames[idx]
    }

    /// UTC weekday index (`0 = Sunday .. 6 = Saturday`) matching `crates/anime/src/catalog.rs::weekday_utc_window`.
    nonisolated static func utcWeekdayIndex(for date: Date) -> Int {
        var utc = Calendar(identifier: .gregorian)
        utc.timeZone = TimeZone(secondsFromGMT: 0) ?? .gmt
        return max(1, min(7, utc.component(.weekday, from: date))) - 1
    }

    /// Mirrors `crates/anime/src/catalog.rs::weekday_utc_window(now_utc, target_wd)` so Swift can select
    /// the exact 1–2 UTC weekday requests whose windows overlap any local calendar day.
    nonisolated static func rustWeekdayUTCWindow(nowUnix: UInt64, targetWeekday: Int) -> (start: UInt64, end: UInt64) {
        let day: UInt64 = 86_400
        let todayDays = nowUnix / day
        let curWd = Int((todayDays + 4) % 7)
        let target = ((targetWeekday % 7) + 7) % 7
        let delta = (target + 7 - curWd) % 7
        let startDay: UInt64 = if delta == 6 && (nowUnix % day) < 12 * 3600 {
            todayDays > 0 ? todayDays - 1 : 0
        } else {
            todayDays + UInt64(delta)
        }
        let start = startDay * day
        return (start, start + day)
    }

    /// Returns the 1–2 UTC weekday API keys whose `crates/anime/src/catalog.rs::weekday_utc_window`
    /// overlaps the user's local calendar day `[dayStart, nextDayStart)`.
    nonisolated static func overlappingUTCWeekdayKeys(
        forLocalDayStart dayStart: Date,
        now: Date = .now,
        calendar: Calendar = .current
    ) -> [String] {
        let nextDayStart = calendar.date(byAdding: .day, value: 1, to: dayStart)
            ?? dayStart.addingTimeInterval(86_400)
        let localStartUnix = UInt64(max(0, floor(dayStart.timeIntervalSince1970)))
        let localEndUnix = UInt64(max(Double(localStartUnix + 1), floor(nextDayStart.timeIntervalSince1970)))
        let nowUnix = UInt64(max(0, floor(now.timeIntervalSince1970)))

        let startWd = utcWeekdayIndex(for: dayStart)
        let endWd = utcWeekdayIndex(for: nextDayStart.addingTimeInterval(-1))
        let candidates = startWd == endWd ? [startWd] : [startWd, endWd]

        var matched: [String] = []
        for wd in candidates {
            let window = rustWeekdayUTCWindow(nowUnix: nowUnix, targetWeekday: wd)
            if window.start < localEndUnix && window.end > localStartUnix {
                matched.append(weekdayNames[wd])
            }
        }
        if matched.isEmpty {
            return candidates.map { weekdayNames[$0] }
        }
        return matched
    }

    /// Fetches all anime airing on the user's **local** today, bridging UTC day boundaries cleanly
    /// and filtering returned slots by `Calendar.current.isDate(airDate, inSameDayAs: todayStart)`.
    static func fetchLocalTodaySchedule(
        client: PolarClient,
        now: Date = .now,
        calendar: Calendar = .current
    ) async -> [AnimeCard] {
        let todayStart = calendar.startOfDay(for: now)
        let utcKeys = overlappingUTCWeekdayKeys(forLocalDayStart: todayStart, now: now, calendar: calendar)
        var combined: [AnimeCard] = []

        await withTaskGroup(of: [AnimeCard].self) { group in
            for key in utcKeys {
                group.addTask {
                    (try? await client.animeSchedule(day: key)) ?? []
                }
            }
            for await slice in group {
                combined.append(contentsOf: slice)
            }
        }

        let localToday = combined.filter { item in
            guard let airingAt = item.airingAt else { return false }
            let airDate = Date(timeIntervalSince1970: TimeInterval(airingAt))
            return calendar.isDate(airDate, inSameDayAs: todayStart)
        }
        return deduplicated(localToday).sorted {
            ($0.airingAt ?? UInt64.max) < ($1.airingAt ?? UInt64.max)
        }
    }

    /// Fetches the full 7-day airing schedule (`animeSchedule(day: nil)`) merged with local Today's
    /// overlapping UTC windows so already-aired earlier-today episodes are also present, ready for
    /// instant client-side local-calendar bucketing without UTC-vs-Local weekday drift.
    static func fetchWeeklySchedule(
        client: PolarClient,
        now: Date = .now,
        calendar: Calendar = .current
    ) async throws -> [AnimeCard] {
        let todayStart = calendar.startOfDay(for: now)
        let todayUTCKeys = overlappingUTCWeekdayKeys(forLocalDayStart: todayStart, now: now, calendar: calendar)

        async let weekTask: [AnimeCard] = client.animeSchedule(day: nil)
        async let todayTask: [AnimeCard] = {
            var slices: [AnimeCard] = []
            await withTaskGroup(of: [AnimeCard].self) { group in
                for key in todayUTCKeys {
                    group.addTask {
                        (try? await client.animeSchedule(day: key)) ?? []
                    }
                }
                for await slice in group {
                    slices.append(contentsOf: slice)
                }
            }
            return slices
        }()

        let weekItems = try await weekTask
        let todayItems = await todayTask

        var seenSlots = Set<String>()
        var merged: [AnimeCard] = []
        merged.reserveCapacity(weekItems.count + todayItems.count)

        for item in todayItems + weekItems {
            let slotKey = "\(item.id):\(item.airingAt ?? 0)"
            if seenSlots.insert(slotKey).inserted {
                merged.append(item)
            }
        }

        return merged.sorted {
            ($0.airingAt ?? UInt64.max) < ($1.airingAt ?? UInt64.max)
        }
    }

    /// Resolves effective mature content policy: restricted profiles ALWAYS hide `18+` titles,
    /// matching desktop `useMatureContent()`.
    static func effectiveMatureMode(stored: String, viewingLimit: ViewingLimit) -> String {
        if viewingLimit.isRestricted { return "hide" }
        switch stored.lowercased() {
        case "blur": return "blur"
        case "hide": return "hide"
        default: return "show"
        }
    }

    static func filterMature(_ items: [AnimeCard], mode: String) -> [AnimeCard] {
        guard mode == "hide" else { return items }
        return items.filter { !$0.mature }
    }

    static func shouldBlurMature(_ item: AnimeCard, mode: String) -> Bool {
        mode == "blur" && item.mature
    }

    /// Resolves an anime quick-play request with `ViewingLimit` enforcement and user-visible toast notice if blocked.
    static func quickPlayRequest(
        for item: AnimeCard,
        card: Card,
        model: AppModel,
        toast: PolarToastCenter?
    ) async -> SourceSheetRequest? {
        let viewing = ViewingLimit.active(for: model)
        if viewing.isRestricted {
            let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
                card,
                anime: item,
                limit: viewing,
                client: model.client,
                allowNetworkRatings: true
            )
            if !allowed {
                toast?.show(ViewingLimit.notice, tone: .warning, icon: "lock.fill")
                return nil
            }
        }
        guard let req = await polarQuickPlayRequest(for: card, model: model) else {
            return nil
        }
        return SourceSheetRequest(
            card: req.card,
            videoId: req.videoId,
            subtitle: req.subtitle,
            season: req.season,
            episode: req.episode,
            episodeTitle: req.episodeTitle,
            resumeAt: req.resumeAt,
            runtimeSec: req.runtimeSec,
            episodes: req.episodes,
            isAnime: true,
            autoStart: req.autoStart
        )
    }

    static func formatLabel(_ raw: String?) -> String? {
        guard let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else { return nil }
        switch raw.uppercased() {
        case "TV": return PolarL10n.string("apple_library.animeFormatTV", defaultValue: "TV")
        case "TV_SHORT": return PolarL10n.string("apple_library.animeFormatTVShort", defaultValue: "TV Short")
        case "MOVIE": return L10n.Media.movie
        case "OVA": return PolarL10n.string("apple_library.animeFormatOVA", defaultValue: "OVA")
        case "ONA": return PolarL10n.string("apple_library.animeFormatONA", defaultValue: "ONA")
        case "SPECIAL": return PolarL10n.string("apple_library.animeFormatSpecial", defaultValue: "Special")
        case "MUSIC": return PolarL10n.string("apple_library.animeGenreMusic", defaultValue: "Music")
        default: return raw
        }
    }

    static func statusLabel(_ raw: String?) -> String? {
        guard let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else { return nil }
        switch raw.uppercased() {
        case "RELEASING": return PolarL10n.string("apple_library.animeStatusAiring", defaultValue: "Airing")
        case "FINISHED": return PolarL10n.string("apple_library.animeStatusFinished", defaultValue: "Finished")
        case "NOT_YET_RELEASED": return L10n.Anime.upcoming
        case "HIATUS": return PolarL10n.string("apple_library.animeStatusOnHiatus", defaultValue: "On Hiatus")
        case "CANCELLED": return PolarL10n.string("apple_library.animeStatusCancelled", defaultValue: "Cancelled")
        default: return raw
        }
    }

    /// Matches `src/lib/anime/format.ts::countdown` (`"3d 4h"`, `"5h 12m"`, `"18m"`).
    static func countdownString(until unixSeconds: UInt64, now: Date = .now) -> String {
        let remaining = Int(Double(unixSeconds) - now.timeIntervalSince1970)
        if remaining <= 0 {
            return PolarL10n.string("apple_library.countdownNow", defaultValue: "now")
        }
        let days = remaining / 86_400
        let hours = (remaining % 86_400) / 3600
        let minutes = (remaining % 3600) / 60
        if days > 0 {
            return PolarL10n.format(
                "apple_library.countdownDaysHours",
                defaultValue: "%1$lldd %2$lldh",
                Int64(days),
                Int64(hours)
            )
        }
        if hours > 0 {
            return PolarL10n.format(
                "apple_library.countdownHoursMinutes",
                defaultValue: "%1$lldh %2$lldm",
                Int64(hours),
                Int64(minutes)
            )
        }
        return PolarL10n.format(
            "apple_library.countdownMinutes",
            defaultValue: "%1$lldm",
            Int64(max(1, minutes))
        )
    }

    static func secondsUntil(_ unixSeconds: UInt64, now: Date = .now) -> Int {
        Int(Double(unixSeconds) - now.timeIntervalSince1970)
    }

    private static let brTagRegex = try? NSRegularExpression(pattern: "<br\\s*/?>")
    private static let htmlTagRegex = try? NSRegularExpression(pattern: "<[^>]+>")
    private static let sourceCreditRegex = try? NSRegularExpression(pattern: "\\(Source:[^)]*\\)", options: .caseInsensitive)
    private static let malRewriteRegex = try? NSRegularExpression(pattern: "\\[Written by MAL Rewrite\\]", options: .caseInsensitive)
    private static let whitespaceCollapseRegex = try? NSRegularExpression(pattern: "\\s+")

    private static func replacing(_ regex: NSRegularExpression?, in text: String, with template: String) -> String {
        guard let regex else { return text }
        let range = NSRange(text.startIndex..., in: text)
        return regex.stringByReplacingMatches(in: text, range: range, withTemplate: template)
    }

    /// Strips residual HTML tags/entities and trailing source credits from AniList synopses.
    static func cleanDescription(_ raw: String?) -> String? {
        guard var text = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty else {
            return nil
        }
        text = replacing(brTagRegex, in: text, with: " ")
        text = replacing(htmlTagRegex, in: text, with: "")
        text = text
            .replacingOccurrences(of: "&quot;", with: "\"")
            .replacingOccurrences(of: "&#039;", with: "'")
            .replacingOccurrences(of: "&apos;", with: "'")
            .replacingOccurrences(of: "&amp;", with: "&")
            .replacingOccurrences(of: "&mdash;", with: "—")
            .replacingOccurrences(of: "&ndash;", with: "–")
        text = replacing(sourceCreditRegex, in: text, with: "")
        text = replacing(malRewriteRegex, in: text, with: "")
        text = replacing(whitespaceCollapseRegex, in: text, with: " ")
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    static func deduplicated(_ list: [AnimeCard]) -> [AnimeCard] {
        var seen = Set<String>()
        return list.filter { seen.insert($0.id).inserted }
    }

    /// Picks the title language configured in Settings → Anime (`"english"`, `"romaji"`, `"native"`).
    static func displayTitle(for item: AnimeCard, preference: String) -> String {
        func nonEmpty(_ value: String?) -> String? {
            guard let trimmed = value?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
                return nil
            }
            return trimmed
        }
        switch preference {
        case "romaji":
            return nonEmpty(item.titleRomaji) ?? nonEmpty(item.titleEnglish) ?? nonEmpty(item.titleNative) ?? item.name
        case "native":
            return nonEmpty(item.titleNative) ?? nonEmpty(item.titleRomaji) ?? nonEmpty(item.titleEnglish) ?? item.name
        default:
            return nonEmpty(item.titleEnglish) ?? nonEmpty(item.titleRomaji) ?? nonEmpty(item.titleNative) ?? item.name
        }
    }

    /// Formats a 0–10 score according to Settings → Anime → Score Format (`"ten"` → `8.6`, `"percent"` → `86%`).
    static func formatScore(_ score: Float?, format: String) -> String? {
        guard let score, score > 0 else { return nil }
        let locale = PolarL10n.shared.locale
        if format == "percent" {
            let pct = Double(Int((score * 10).rounded())) / 100.0
            return pct.formatted(.percent.precision(.fractionLength(0)).locale(locale))
        }
        return Double(score).formatted(.number.precision(.fractionLength(1)).locale(locale))
    }

    /// Builds a `Card` honoring the user's preferred anime title script and score format.
    static func card(for item: AnimeCard, titlePreference: String, scoreFormat: String) -> Card {
        Card(
            id: item.id,
            kind: item.kind,
            name: displayTitle(for: item, preference: titlePreference),
            poster: item.poster,
            background: item.background,
            logo: item.logo,
            releaseInfo: item.year.map(String.init),
            rating: formatScore(item.score, format: scoreFormat)
        )
    }

    static func cardAccessibilityLabel(
        for item: AnimeCard,
        includeAiring: Bool = false,
        now: Date = .now,
        titlePreference: String = "english",
        scoreFormat: String = "ten",
        showCountdown: Bool = true,
        showRatings: Bool = true,
        isSaved: Bool = false
    ) -> String {
        var parts: [String] = [displayTitle(for: item, preference: titlePreference)]
        if let fmt = formatLabel(item.format) { parts.append(fmt) }
        if let year = item.year { parts.append(String(year)) }
        if showRatings, let formatted = formatScore(item.score, format: scoreFormat) {
            parts.append(PolarL10n.format("apple_library.animeRatedA11y", defaultValue: "Rated %1$@", formatted))
        }
        if isSaved {
            parts.append(PolarL10n.string("apple_library.inMyList", defaultValue: "In My List"))
        }
        if includeAiring, let ep = item.airingEpisode {
            if let airingAt = item.airingAt {
                let left = secondsUntil(airingAt, now: now)
                let clock = localClockTime(unixSeconds: airingAt)
                if left <= 0 {
                    parts.append(
                        PolarL10n.format(
                            "apple_library.animeEpAiredAtA11y",
                            defaultValue: "Episode %1$lld, aired at %2$@",
                            Int64(ep),
                            clock
                        )
                    )
                } else if showCountdown {
                    parts.append(
                        PolarL10n.format(
                            "apple_library.animeEpAirsInA11y",
                            defaultValue: "Episode %1$lld, airs at %2$@, in %3$@",
                            Int64(ep),
                            clock,
                            countdownString(until: airingAt, now: now)
                        )
                    )
                } else {
                    parts.append(
                        PolarL10n.format(
                            "apple_library.animeEpAirsAtA11y",
                            defaultValue: "Episode %1$lld, airs at %2$@",
                            Int64(ep),
                            clock
                        )
                    )
                }
            } else {
                parts.append(L10n.Media.episodeNumber(episode: Int(ep)))
            }
        } else if let label = localizedSeasonLabel(item.seasonLabel) {
            parts.append(label)
        }
        if item.mature {
            parts.append(PolarL10n.string("apple_library.animeMatureA11y", defaultValue: "Mature 18+"))
        }
        return parts.joined(separator: ", ")
    }
}

// MARK: - Shared Anime Mature Overlay & Context Menu

/// Frosted 18+ cover rendered over mature anime artwork when Mature Content is set to `"blur"`.
struct AnimeMatureCoverOverlay: View {
    var compact: Bool = false
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    var body: some View {
        ZStack {
            if reduceTransparency {
                PolarColors.onArtworkCanvas.opacity(0.92)
            } else {
                Rectangle()
                    .fill(.ultraThinMaterial)
                    .overlay(PolarColors.onArtworkScrim)
            }

            VStack(spacing: compact ? 2 : 4) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.polar(compact ? 12 : 16, weight: .semibold, relativeTo: .caption))
                    .foregroundStyle(PolarColors.onArtworkInk.opacity(0.92))
                Text("18+")
                    .font(.polar(compact ? 10 : 11, weight: .bold, relativeTo: .caption2).monospacedDigit())
                    .foregroundStyle(PolarColors.onArtworkInk)
            }
            .padding(.horizontal, compact ? 6 : 10)
            .padding(.vertical, compact ? 4 : 6)
            .background(PolarColors.onArtworkCanvas.opacity(0.55), in: Capsule())
            .overlay(Capsule().strokeBorder(PolarColors.onArtworkHairline, lineWidth: 0.75))
            .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Anime-aware native context menu following Polarity's spec action order:
/// `Play/Resume · My List · Watched · Add to Playlist… · Go to Show (with full AnimeCard metadata) · Share (text-only)`.
struct AnimeCardContextMenu: View {
    let item: AnimeCard
    let displayCard: Card
    @Bindable var model: AppModel
    var onQuickPlay: (() -> Void)? = nil

    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarToast) private var polarToast
    @Environment(\.polarWatchedThreshold) private var watchedThreshold

    private var isResumable: Bool {
        model.continueWatchingMetaIDs.contains(item.id)
    }

    private var isMovieWatched: Bool {
        guard displayCard.kind == "movie",
              model.watchHistoryMetaIDs.contains(displayCard.id) else { return false }
        return model.watchHistory.contains { entry in
            entry.metaId == displayCard.id
                && entry.duration > 0
                && entry.progressFraction >= watchedThreshold
        }
    }

    private var shareText: String {
        if let year = item.year {
            return "\(displayCard.name) (\(year))"
        }
        return displayCard.name
    }

    var body: some View {
        let saved = model.isSaved(displayCard.id)

        if let onQuickPlay {
            Button {
                PolarHaptics.impact(.light)
                onQuickPlay()
            } label: {
                Label(isResumable ? L10n.Detail.resume : L10n.Detail.play, systemImage: "play.fill")
            }
        }

        Button(role: saved ? .destructive : nil) {
            PolarHaptics.impact(.light)
            model.toggleLibrary(card: displayCard)
        } label: {
            Label(
                saved
                    ? PolarL10n.string("apple_library.removeFromMyList", defaultValue: "Remove from My List")
                    : PolarL10n.string("apple_library.addToMyList", defaultValue: "Add to My List"),
                systemImage: saved ? "bookmark.slash" : "bookmark"
            )
        }

        if displayCard.kind == "movie" {
            let watched = isMovieWatched
            Button {
                PolarHaptics.selection()
                if watched {
                    let prior = model.watchHistory.first { entry in
                        entry.metaId == displayCard.id
                            && entry.duration > 0
                            && entry.progressFraction >= watchedThreshold
                    }
                    let targetVideoId = prior?.videoId ?? displayCard.id
                    model.markUnwatched(videoId: targetVideoId)
                    if let prior {
                        polarToast?.showUndo(
                            PolarL10n.string("apple_browse.markedAsUnwatched", defaultValue: "Marked as Unwatched")
                        ) {
                            model.restoreResumes([prior])
                        }
                    }
                } else {
                    let priorInProgress = model.continueWatching.first { $0.metaId == displayCard.id }
                    let targetVideoId = priorInProgress?.videoId ?? displayCard.id
                    let estimatedDuration: Double = {
                        if let existing = priorInProgress?.duration, existing > 0 { return existing }
                        if let mins = item.duration, mins > 0 { return Double(mins) * 60.0 }
                        return 5400
                    }()
                    let entry = Resume(
                        metaId: displayCard.id,
                        videoId: targetVideoId,
                        kind: displayCard.kind,
                        name: displayCard.name,
                        poster: displayCard.poster,
                        background: displayCard.background,
                        season: nil,
                        episode: nil,
                        episodeTitle: nil,
                        position: estimatedDuration,
                        duration: estimatedDuration,
                        streamJson: priorInProgress?.streamJson ?? "{}",
                        updatedAt: UInt64(Date().timeIntervalSince1970 * 1000)
                    )
                    model.markWatched(resume: entry)
                    polarToast?.showUndo(
                        PolarL10n.string("apple_browse.markedAsWatched", defaultValue: "Marked as Watched")
                    ) {
                        if let priorInProgress {
                            model.restoreResumes([priorInProgress])
                        } else {
                            model.markUnwatched(videoId: targetVideoId)
                        }
                    }
                }
            } label: {
                Label(
                    watched ? L10n.Detail.markUnwatched : L10n.Detail.markWatched,
                    systemImage: watched ? "arrow.uturn.backward.circle" : "checkmark.circle"
                )
            }
        }

        if !model.playlists.isEmpty {
            Menu {
                ForEach(model.playlists, id: \.id) { playlist in
                    let included = playlist.items.contains { $0.id == displayCard.id }
                    Button {
                        PolarHaptics.selection()
                        try? model.togglePlaylistMembership(playlistId: playlist.id, card: displayCard)
                    } label: {
                        if included {
                            Label(playlist.name, systemImage: "checkmark")
                        } else {
                            Text(playlist.name)
                        }
                    }
                }
            } label: {
                Label(
                    PolarL10n.string("apple_library.addToPlaylistEllipsis", defaultValue: "Add to Playlist…"),
                    systemImage: "text.badge.plus"
                )
            }
        }

        if let drawer {
            Button {
                drawer.open(card: displayCard, anime: item)
            } label: {
                Label(
                    displayCard.kind == "series"
                        ? PolarL10n.string("apple_library.goToShow", defaultValue: "Go to Show")
                        : PolarL10n.string("apple_library.goToMovie", defaultValue: "Go to Movie"),
                    systemImage: "info.circle"
                )
            }
        }

        Divider()

        ShareLink(item: shareText) {
            Label(PolarL10n.string("apple_library.share", defaultValue: "Share"), systemImage: "square.and.arrow.up")
        }
    }
}

/// Leaf anime poster cell isolating `model.isSaved(item.id)` observation so toggling My List
/// never invalidates parent Anime shelves or browse grids.
struct AnimePosterCardLeaf: View {
    let item: AnimeCard
    let displayCard: Card
    @Bindable var model: AppModel
    let titleText: String
    let caption: String?
    let blurMature: Bool
    let includeAiring: Bool
    var fixedWidth: CGFloat? = nil
    var logoURL: String? = nil
    let animeTitles: String
    let animeScoreFormat: String
    let animeCardCountdown: Bool
    let onQuickPlay: () -> Void

    @Environment(\.polarCardStyle) private var cardStyle

    var body: some View {
        let saved = model.isSaved(item.id)
        let hasInlineRating = cardStyle.ratingsShown && !cardStyle.ratingOnPoster && !(displayCard.rating ?? "").isEmpty

        TitleDrawerButton(
            card: displayCard,
            anime: item,
            imageURL: item.poster ?? item.posterFallback ?? item.background,
            cornerRadius: PolarRadii.poster,
            accessibilityLabel: AnimeCatalogHelpers.cardAccessibilityLabel(
                for: item,
                includeAiring: includeAiring,
                titlePreference: animeTitles,
                scoreFormat: animeScoreFormat,
                showCountdown: animeCardCountdown,
                showRatings: cardStyle.ratingsShown,
                isSaved: saved
            )
        ) {
            VStack(alignment: .leading, spacing: 6) {
                posterArtwork(saved: saved)

                if cardStyle.showTitles || cardStyle.showDetails || hasInlineRating {
                    VStack(alignment: .leading, spacing: 2) {
                        if cardStyle.showTitles {
                            Text(titleText)
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                        }
                        if cardStyle.showDetails || hasInlineRating {
                            HStack(spacing: 6) {
                                if hasInlineRating, let rating = displayCard.rating {
                                    PolarInlineRating(rating: rating)
                                        .fixedSize(horizontal: true, vertical: false)
                                }
                                if cardStyle.showDetails {
                                    if let caption {
                                        Text(caption)
                                            .font(.polar(11, weight: .regular, relativeTo: .caption2).monospacedDigit())
                                            .foregroundStyle(PolarColors.inkSecondary)
                                            .lineLimit(1)
                                    } else if !hasInlineRating {
                                        Text(" ")
                                            .font(.polar(11, weight: .regular, relativeTo: .caption2))
                                            .lineLimit(1)
                                            .opacity(0)
                                            .accessibilityHidden(true)
                                    }
                                }
                            }
                        }
                    }
                    .frame(width: fixedWidth, alignment: .topLeading)
                    .frame(maxWidth: fixedWidth == nil ? .infinity : nil, alignment: .topLeading)
                }
            }
            .frame(width: fixedWidth, alignment: .topLeading)
        }
        .contextMenu {
            AnimeCardContextMenu(
                item: item,
                displayCard: displayCard,
                model: model,
                onQuickPlay: onQuickPlay
            )
        }
        .accessibilityHint(PolarL10n.string("apple_library.opensAnimeDetailsHint", defaultValue: "Opens anime details"))
    }

    @ViewBuilder
    private func posterArtwork(saved: Bool) -> some View {
        let base = PosterCard(
            card: displayCard,
            isSaved: saved,
            showCaption: false,
            fallbackPosterURL: item.posterFallback,
            logoURL: logoURL ?? item.logo,
            overlayTitleOnTextlessArt: true
        )
        .overlay {
            if blurMature {
                AnimeMatureCoverOverlay()
                    .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
            }
        }

        if let fixedWidth {
            base.frame(width: fixedWidth, height: (fixedWidth * 1.5).rounded())
        } else {
            base.aspectRatio(2.0 / 3.0, contentMode: .fit)
        }
    }
}

// MARK: - Anime Browse & Filter

/// Searchable & filterable Anime catalog powered by `PolarClient.animeBrowse`.
struct AnimeBrowseView: View {
    @Bindable var model: AppModel
    var customTitle: String? = nil

    private let initialFilterSignature: String

    @State private var searchText = ""
    @State private var genre: String
    @State private var tag: String
    @State private var format: String
    @State private var status: String
    @State private var season: String
    @State private var year: Int
    @State private var sort: String

    @State private var items: [AnimeCard] = []
    @State private var page: UInt32 = 1
    @State private var hasNextPage = false
    @State private var loading = true
    @State private var loadingMore = false
    @State private var errorMessage: String?
    @State private var paginationError: String?
    @State private var requestToken = 0
    @State private var loadedScopeKey = ""
    @State private var showingFiltersSheet = false

    @State private var quickPlayingId: String?
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @Namespace private var browseChipGlass

    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarToast) private var polarToast
    @Environment(\.polarL10n) private var polarL10n

    @AppStorage("polarity.prefs.animeTitles") private var animeTitles = "english"
    @AppStorage("polarity.prefs.animeScoreFormat") private var animeScoreFormat = "ten"
    @AppStorage("polarity.prefs.animeCardCountdown") private var animeCardCountdown = true
    @AppStorage(AnimeCatalogHelpers.matureContentStorageKey) private var matureContent = "show"

    init(
        model: AppModel,
        initialGenre: String = "",
        initialTag: String = "",
        initialFormat: String = "",
        initialStatus: String = "",
        initialSeason: String = "",
        initialYear: Int = 0,
        initialSort: String = "POPULARITY_DESC",
        customTitle: String? = nil
    ) {
        self.model = model
        self.customTitle = customTitle
        self.initialFilterSignature = "\(initialGenre)|\(initialTag)|\(initialFormat)|\(initialStatus)|\(initialSeason)|\(initialYear)|\(initialSort)"
        _genre = State(initialValue: initialGenre)
        _tag = State(initialValue: initialTag)
        _format = State(initialValue: initialFormat)
        _status = State(initialValue: initialStatus)
        _season = State(initialValue: initialSeason)
        _year = State(initialValue: initialYear)
        _sort = State(initialValue: initialSort)
    }

    private var isRegular: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var isCompactHeight: Bool {
        verticalSizeClass == .compact
    }

    private var horizontalGutter: CGFloat {
        isRegular ? 26 : PolarSpacing.md
    }

    private var effectiveMatureMode: String {
        AnimeCatalogHelpers.effectiveMatureMode(
            stored: matureContent,
            viewingLimit: ViewingLimit.active(for: model)
        )
    }

    /// Adaptive poster columns: `min: 140` on `.regular` (iPad gutter `26pt`, gap `16pt`),
    /// `min: 104` on `.compact` (gap `8pt`), scaling with Settings → Appearance → Card Size.
    private var columns: [GridItem] {
        let minWidth: CGFloat = isRegular
            ? max(140, (cardStyle.posterWidth * (164.0 / 110.0)).rounded())
            : max(104, cardStyle.posterWidth - 2)
        let spacing: CGFloat = isRegular ? 16 : 8
        return [GridItem(.adaptive(minimum: minWidth, maximum: minWidth * 1.45), spacing: spacing)]
    }

    /// Compact removable chips only for filters set inside the Filter sheet (Genre & Sort live directly in the 2-chip bar).
    private var sheetActiveFilters: [(id: String, label: String, clear: () -> Void)] {
        var list: [(id: String, label: String, clear: () -> Void)] = []
        if !tag.isEmpty {
            list.append(("tag", AnimeCatalogHelpers.tagLabel(tag), { tag = "" }))
        }
        if !format.isEmpty, let label = AnimeCatalogHelpers.formatLabel(format) {
            list.append(("format", label, { format = "" }))
        }
        if !status.isEmpty, let label = AnimeCatalogHelpers.statusLabel(status) {
            list.append(("status", label, { status = "" }))
        }
        if !season.isEmpty, let opt = AnimeSeasonOption(rawValue: season) {
            list.append(("season", opt.label, { season = "" }))
        }
        if year > 0 {
            list.append(("year", String(year), { year = 0 }))
        }
        return list
    }

    private var hasAnyFilter: Bool {
        !genre.isEmpty || !sheetActiveFilters.isEmpty || sort != "POPULARITY_DESC"
    }

    /// Discrete filter signature (excludes `searchText` so selection haptics never fire on keystrokes).
    private var discreteFilterSignature: String {
        "\(genre)|\(tag)|\(format)|\(status)|\(season)|\(year)|\(sort)"
    }

    private var profileScopeKey: String {
        "\(BrowseSessionScope.browseScopeKey(model: model))|\(model.settings.tmdbAnimeCatalogs)|\(effectiveMatureMode)"
    }

    private var requestFilterKey: String {
        "\(model.client != nil)|\(searchText.trimmingCharacters(in: .whitespacesAndNewlines))|\(discreteFilterSignature)|\(profileScopeKey)"
    }

    /// Updates dynamically whenever the user edits/clears filters or searches instead of freezing `customTitle`.
    private var navigationHeading: String {
        let trimmedSearch = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
        if discreteFilterSignature == initialFilterSignature,
           trimmedSearch.isEmpty,
           let customTitle,
           !customTitle.isEmpty {
            return customTitle
        }
        if !genre.isEmpty && tag.isEmpty && format.isEmpty && season.isEmpty && year == 0 && status.isEmpty {
            return PolarL10n.format(
                "apple_library.animeCategoryHeading",
                defaultValue: "%1$@ Anime",
                AnimeCatalogHelpers.genreLabel(genre)
            )
        }
        if !tag.isEmpty && genre.isEmpty && format.isEmpty && season.isEmpty && year == 0 && status.isEmpty {
            return PolarL10n.format(
                "apple_library.animeCategoryHeading",
                defaultValue: "%1$@ Anime",
                AnimeCatalogHelpers.tagLabel(tag)
            )
        }
        if !season.isEmpty, let opt = AnimeSeasonOption(rawValue: season), year > 0, genre.isEmpty, tag.isEmpty, format.isEmpty, status.isEmpty {
            return PolarL10n.format(
                "apple_library.animeSeasonYearTitle",
                defaultValue: "%1$@ %2$@ Anime",
                opt.label,
                String(year)
            )
        }
        if format == "MOVIE" && genre.isEmpty && tag.isEmpty && season.isEmpty && year == 0 && status.isEmpty {
            return L10n.Anime.movies
        }
        if !genre.isEmpty {
            return PolarL10n.format(
                "apple_library.animeCategoryHeading",
                defaultValue: "%1$@ Anime",
                AnimeCatalogHelpers.genreLabel(genre)
            )
        }
        if genre.isEmpty && sheetActiveFilters.isEmpty && trimmedSearch.isEmpty {
            switch sort {
            case "TRENDING_DESC": return PolarL10n.string("apple_library.animeTrendingNow", defaultValue: "Trending Now")
            case "SCORE_DESC": return PolarL10n.string("apple_library.animeHighestRatedTitle", defaultValue: "Highest Rated Anime")
            default: break
            }
        }
        return L10n.Anime.browseAll
    }

    var body: some View {
        let scopeMatches = loadedScopeKey == profileScopeKey
        let visibleItems = scopeMatches ? items : []
        let activeLoading = scopeMatches ? loading : true
        let activeError = scopeMatches ? errorMessage : nil

        VStack(spacing: 0) {
            if !isCompactHeight {
                filterBar

                if !sheetActiveFilters.isEmpty {
                    activeFilterChipsBar
                }
            }

            ScrollView {
                if isCompactHeight {
                    filterBar
                    if !sheetActiveFilters.isEmpty {
                        activeFilterChipsBar
                    }
                }

                ZStack(alignment: .top) {
                    if visibleItems.isEmpty && activeLoading {
                        LazyVGrid(columns: columns, spacing: isRegular ? 18 : 14) {
                            ForEach(0..<12, id: \.self) { idx in
                                BrowsePosterCardSkeleton(
                                    cardStyle: cardStyle,
                                    width: nil,
                                    staggerIndex: idx
                                )
                            }
                        }
                        .padding(.horizontal, horizontalGutter)
                        .padding(.vertical, PolarSpacing.md)
                        .transition(.opacity)
                    } else if let activeError, visibleItems.isEmpty {
                        PolarErrorState(
                            title: PolarL10n.string("apple_library.animeLoadErrorTitle", defaultValue: "Couldn't Load Anime"),
                            message: activeError,
                            icon: "wifi.exclamationmark",
                            onRetry: { Task { await loadPage(reset: true) } }
                        )
                        .padding(.top, 48)
                        .transition(.opacity)
                    } else if visibleItems.isEmpty {
                        let restricted = ViewingLimit.active(for: model).isRestricted
                        PolarEmptyState(
                            icon: "sparkles",
                            title: PolarL10n.string("apple_library.animeNoMatchesTitle", defaultValue: "No Anime Matched"),
                            message: restricted
                                ? PolarL10n.format(
                                    "apple_library.animeNoMatchesRestricted",
                                    defaultValue: "%1$@. Try clearing a filter or searching another title.",
                                    ViewingLimit.notice
                                )
                                : PolarL10n.string(
                                    "apple_library.animeNoMatchesMessage",
                                    defaultValue: "Try clearing a filter or searching another title."
                                ),
                            actionTitle: (hasAnyFilter || !searchText.isEmpty)
                                ? PolarL10n.string("apple_library.clearAllFilters", defaultValue: "Clear All Filters")
                                : nil,
                            actionIcon: "arrow.counterclockwise",
                            action: (hasAnyFilter || !searchText.isEmpty) ? { clearAllFilters() } : nil
                        )
                        .padding(.top, 48)
                        .transition(.opacity)
                    } else {
                        VStack(spacing: 0) {
                            ZStack(alignment: .top) {
                                LazyVGrid(columns: columns, spacing: isRegular ? 18 : 14) {
                                    ForEach(Array(visibleItems.enumerated()), id: \.element.id) { index, item in
                                        browsePosterCell(item)
                                            .onAppear {
                                                let threshold = max(0, visibleItems.count - 4)
                                                if index >= threshold, hasNextPage, !loading, !loadingMore, paginationError == nil {
                                                    Task { await loadPage(reset: false) }
                                                }
                                            }
                                    }

                                    if loadingMore {
                                        ForEach(0..<3, id: \.self) { idx in
                                            BrowsePosterCardSkeleton(
                                                cardStyle: cardStyle,
                                                width: nil,
                                                staggerIndex: idx
                                            )
                                            .transition(.opacity)
                                        }
                                    }
                                }
                                .padding(.horizontal, horizontalGutter)
                                .padding(.vertical, PolarSpacing.md)
                                .opacity(activeLoading ? 0.52 : 1.0)
                                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: activeLoading)

                                if activeLoading {
                                    PolarSpinner(controlSize: .small)
                                        .padding(.horizontal, 14)
                                        .padding(.vertical, 8)
                                        .polarGlass(in: Capsule())
                                        .padding(.top, PolarSpacing.sm)
                                        .transition(.opacity)
                                }
                            }

                            if let paginationError {
                                VStack(spacing: 8) {
                                    Text(CoreDiagnostics.redact(paginationError))
                                        .polarText(.caption)
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .multilineTextAlignment(.center)
                                    Button(PolarL10n.string("apple_library.retryLoadingMore", defaultValue: "Retry Loading More")) {
                                        self.paginationError = nil
                                        Task { await loadPage(reset: false) }
                                    }
                                    .buttonStyle(PolarGlassButtonStyle())
                                }
                                .padding(.horizontal, horizontalGutter)
                                .padding(.bottom, PolarSpacing.lg)
                            }
                        }
                        .transition(.opacity)
                    }
                }
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: visibleItems.isEmpty && activeLoading)
            }
            .polarImmediateScrollTouches()
            .scrollDismissesKeyboard(.interactively)
            .refreshable {
                await loadPage(reset: true)
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(navigationHeading)
        .navigationBarTitleDisplayMode(.inline)
        .searchable(
            text: $searchText,
            placement: .navigationBarDrawer(displayMode: isCompactHeight ? .automatic : .always),
            prompt: PolarL10n.string("apple_library.animeSearchPrompt", defaultValue: "Search anime")
        )
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    showingFiltersSheet = true
                } label: {
                    Image(systemName: sheetActiveFilters.isEmpty ? "slider.horizontal.3" : "line.3.horizontal.decrease.circle.fill")
                        .font(.polar(18, weight: .regular, relativeTo: .body))
                        .foregroundStyle(PolarColors.ink)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(
                    sheetActiveFilters.isEmpty
                        ? PolarL10n.string("apple_library.allFilters", defaultValue: "All Filters")
                        : PolarL10n.format(
                            "apple_library.allFiltersActiveA11y",
                            defaultValue: "All Filters, %1$lld active",
                            Int64(sheetActiveFilters.count)
                        )
                )
            }
        }
        .sheet(isPresented: $showingFiltersSheet) {
            AnimeFiltersSheetView(
                model: model,
                sort: $sort,
                genre: $genre,
                tag: $tag,
                format: $format,
                status: $status,
                season: $season,
                year: $year,
                matureContent: $matureContent,
                hasActiveFilters: hasAnyFilter,
                onReset: clearAllFilters,
                onDone: { showingFiltersSheet = false }
            )
            .polarityPreferences(model.settings)
            .preferredColorScheme(model.settings.resolvedColorScheme)
            .tint(PolarColors.ink)
        }
        .fullScreenCover(item: $quickPlayRequest, onDismiss: {
            if openSettingsAfterSourcesDismiss {
                openSettingsAfterSourcesDismiss = false
                model.showingSettings = true
            }
        }) { request in
            SourcesOverlayView(
                request: request,
                model: model,
                onRequestSettings: { openSettingsAfterSourcesDismiss = true }
            )
            .polarityPreferences(model.settings)
            .environment(\.polarToast, polarToast)
        }
        .sensoryFeedback(.selection, trigger: discreteFilterSignature)
        .task(id: requestFilterKey) {
            let scope = profileScopeKey
            if loadedScopeKey != scope {
                items = []
                page = 1
                hasNextPage = false
                errorMessage = nil
                paginationError = nil
                loading = true
                loadedScopeKey = scope
            }
            let debounceMs = searchText.isEmpty ? 60 : 280
            try? await Task.sleep(for: .milliseconds(debounceMs))
            guard !Task.isCancelled else { return }
            await loadPage(reset: true)
        }
    }

    private func browsePosterCell(_ item: AnimeCard) -> some View {
        let displayCard = AnimeCatalogHelpers.card(for: item, titlePreference: animeTitles, scoreFormat: animeScoreFormat)
        let titleText = AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles)
        let blurMature = AnimeCatalogHelpers.shouldBlurMature(item, mode: effectiveMatureMode)
        let subtitleText: String? = {
            if let label = AnimeCatalogHelpers.localizedSeasonLabel(item.seasonLabel) { return label }
            if animeCardCountdown, let airingAt = item.airingAt, AnimeCatalogHelpers.secondsUntil(airingAt) > 0 {
                return PolarL10n.format(
                    "apple_library.inCountdown",
                    defaultValue: "in %1$@",
                    AnimeCatalogHelpers.countdownString(until: airingAt)
                )
            }
            var parts: [String] = []
            if let year = item.year { parts.append(String(year)) }
            if let fmt = AnimeCatalogHelpers.formatLabel(item.format) { parts.append(fmt) }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        }()

        return AnimePosterCardLeaf(
            item: item,
            displayCard: displayCard,
            model: model,
            titleText: titleText,
            caption: subtitleText,
            blurMature: blurMature,
            includeAiring: item.airingEpisode != nil,
            fixedWidth: nil,
            logoURL: item.logo,
            animeTitles: animeTitles,
            animeScoreFormat: animeScoreFormat,
            animeCardCountdown: animeCardCountdown,
            onQuickPlay: {
                Task { await quickPlay(item, card: displayCard) }
            }
        )
    }

    private var filterBar: some View {
        let currentGenreLabel = genre.isEmpty
            ? PolarL10n.string("apple_library.animeGenreLabel", defaultValue: "Genre")
            : AnimeCatalogHelpers.genreLabel(genre)
        let currentSortLabel = AnimeCatalogHelpers.sorts.first(where: { $0.id == sort })?.label
            ?? PolarL10n.string("apple_library.sortLabel", defaultValue: "Sort")
        return ScrollView(.horizontal, showsIndicators: false) {
            PolarGlassChipGroup {
                Menu {
                    Picker(PolarL10n.string("apple_library.animeGenreLabel", defaultValue: "Genre"), selection: $genre) {
                        Text(L10n.Browse.allGenres).tag("")
                        ForEach(AnimeCatalogHelpers.genres, id: \.self) { g in
                            Text(AnimeCatalogHelpers.genreLabel(g)).tag(g)
                        }
                    }
                } label: {
                    filterMenuChipLabel(title: currentGenreLabel, selected: !genre.isEmpty)
                }
                .accessibilityLabel(
                    genre.isEmpty
                        ? PolarL10n.string("apple_library.animeGenreFilterA11y", defaultValue: "Genre filter")
                        : PolarL10n.format("apple_library.animeGenreSelectedA11y", defaultValue: "Genre: %1$@", currentGenreLabel)
                )

                Menu {
                    Picker(PolarL10n.string("apple_library.sortLabel", defaultValue: "Sort"), selection: $sort) {
                        ForEach(AnimeCatalogHelpers.sorts, id: \.id) { s in
                            Text(s.label).tag(s.id)
                        }
                    }
                } label: {
                    filterMenuChipLabel(title: currentSortLabel, selected: sort != "POPULARITY_DESC")
                }
                .accessibilityLabel(
                    PolarL10n.format("apple_library.sortByValueA11y", defaultValue: "Sort by %1$@", currentSortLabel)
                )
            }
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, PolarSpacing.xs)
        }
        .scrollClipDisabled(!isCompactHeight)
        .polarImmediateScrollTouches()
        .id(polarL10n.layoutDirection)
    }

    private var activeFilterChipsBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            PolarGlassChipGroup {
                ForEach(sheetActiveFilters, id: \.id) { filter in
                    PolarGlassChip(
                        active: true,
                        glassID: ("browse-filter-\(filter.id)", browseChipGlass),
                        action: {
                            withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                                filter.clear()
                            }
                        }
                    ) {
                        Text(filter.label)
                            .monospacedDigit()
                            .lineLimit(1)
                        Image(systemName: "xmark")
                            .font(.polar(11, weight: .bold, relativeTo: .caption2))
                    }
                    .accessibilityLabel(
                        PolarL10n.format("apple_library.removeFilterA11y", defaultValue: "Remove %1$@ filter", filter.label)
                    )
                }

                if sheetActiveFilters.count > 1 {
                    PolarGlassChip(
                        active: false,
                        glassID: ("browse-clear-all", browseChipGlass),
                        action: {
                            withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.snappy) {
                                clearAllFilters()
                            }
                        }
                    ) {
                        Text(PolarL10n.string("apple_library.clearAll", defaultValue: "Clear All"))
                            .lineLimit(1)
                    }
                    .accessibilityLabel(
                        PolarL10n.string("apple_library.clearAllFiltersA11y", defaultValue: "Clear all active filters")
                    )
                }
            }
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, 4)
            .padding(.bottom, 4)
        }
        .scrollClipDisabled(!isCompactHeight)
        .polarImmediateScrollTouches()
        .id(polarL10n.layoutDirection)
    }

    /// Native `Menu` label styled identically to `PolarGlassChip` (`r11`, `minHeight: 44`, iOS 26 Liquid Glass).
    private func filterMenuChipLabel(title: String, selected: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.chip, style: .continuous)
        return HStack(spacing: 6) {
            Text(title)
                .monospacedDigit()
                .lineLimit(1)
            Image(systemName: "chevron.down")
                .font(.polar(11, weight: .bold, relativeTo: .caption2))
                .foregroundStyle(PolarColors.inkSecondary)
        }
        .polarText(.chip)
        .foregroundStyle(PolarColors.ink)
        .padding(.horizontal, 15)
        .frame(minHeight: 44)
        .contentShape(shape)
        .polarGlass(
            in: shape,
            interactive: true,
            tint: selected ? PolarColors.ink.opacity(0.22) : nil
        )
    }

    private func clearAllFilters() {
        genre = ""
        tag = ""
        format = ""
        status = ""
        season = ""
        year = 0
        sort = "POPULARITY_DESC"
        searchText = ""
    }

    private func quickPlay(_ item: AnimeCard, card: Card) async {
        guard quickPlayingId == nil else { return }
        quickPlayingId = item.id
        defer { quickPlayingId = nil }
        if let req = await AnimeCatalogHelpers.quickPlayRequest(
            for: item,
            card: card,
            model: model,
            toast: polarToast
        ) {
            quickPlayRequest = req
        }
    }

    private func loadPage(reset: Bool) async {
        let scope = profileScopeKey
        if loadedScopeKey != scope {
            items = []
            page = 1
            hasNextPage = false
            errorMessage = nil
            paginationError = nil
            loadedScopeKey = scope
        }
        guard let client = model.client else {
            if model.isBootstrapping {
                loading = items.isEmpty
                errorMessage = nil
                return
            }
            loading = false
            errorMessage = PolarL10n.string("apple_library.coreUnavailable", defaultValue: "Polarity core is unavailable.")
            return
        }

        let token: Int
        if reset {
            requestToken += 1
            token = requestToken
            loading = true
            loadingMore = false
            errorMessage = nil
            paginationError = nil
        } else {
            guard !loading, !loadingMore, hasNextPage else { return }
            token = requestToken
            loadingMore = true
            paginationError = nil
        }

        let trimmedSearch = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
        let clampedYear: UInt16 = year > 0 && year <= Int(UInt16.max) ? UInt16(year) : 0
        let viewing = ViewingLimit.active(for: model)
        let matureMode = effectiveMatureMode

        var currentPage: UInt32 = reset ? 1 : page + 1
        var collected: [AnimeCard] = []
        var moreAvailable = false
        let maxBackfillPages = 3
        var pagesFetched = 0

        do {
            while pagesFetched < maxBackfillPages {
                let browseFilter = AnimeBrowseFilter(
                    search: trimmedSearch,
                    genre: genre,
                    season: season,
                    year: clampedYear,
                    format: format,
                    status: status,
                    sort: sort,
                    page: currentPage
                )

                let result = tag.isEmpty
                    ? try await client.animeBrowse(filter: browseFilter)
                    : try await client.animeBrowseTagged(filter: browseFilter, tag: tag)
                guard token == requestToken, !Task.isCancelled else { return }

                let viewingAllowed = await ViewingLimitCertificationResolver.shared.filterAnime(
                    result.items,
                    limit: viewing,
                    client: client
                )
                guard token == requestToken, !Task.isCancelled else { return }

                let filtered = AnimeCatalogHelpers.filterMature(viewingAllowed, mode: matureMode)
                collected.append(contentsOf: filtered)
                moreAvailable = result.hasNextPage
                pagesFetched += 1

                if !collected.isEmpty || !moreAvailable {
                    break
                }
                currentPage += 1
            }

            let newlyAdded: [AnimeCard]
            if reset {
                let deduped = AnimeCatalogHelpers.deduplicated(collected)
                items = deduped
                newlyAdded = deduped
            } else {
                var seen = Set(items.map(\.id))
                let unique = collected.filter { seen.insert($0.id).inserted }
                items.append(contentsOf: unique)
                newlyAdded = unique
            }
            page = currentPage
            hasNextPage = moreAvailable
            errorMessage = nil
            paginationError = nil
            let prefetchURLs = newlyAdded.prefix(12).compactMap { $0.poster ?? $0.posterFallback ?? $0.background }
            if !prefetchURLs.isEmpty {
                await ImagePipeline.shared.prefetch(urls: prefetchURLs, maxPixelSize: 640)
            }
        } catch is CancellationError {
            return
        } catch {
            guard token == requestToken, !Task.isCancelled else { return }
            if reset {
                items = []
                hasNextPage = false
                errorMessage = error.localizedDescription
            } else {
                paginationError = error.localizedDescription
            }
        }

        if token == requestToken {
            loading = false
            loadingMore = false
        }
    }
}

// MARK: - Shared Anime Filters Sheet

/// Shared Anime catalog filters sheet (Sort, Genre/Theme, Format, Status, Season, Year, Mature content)
/// reused by both `AnimeBrowseView` and `AnimeHubView`'s inline category view.
struct AnimeFiltersSheetView: View {
    @Bindable var model: AppModel
    @Binding var sort: String
    @Binding var genre: String
    @Binding var tag: String
    @Binding var format: String
    @Binding var status: String
    @Binding var season: String
    @Binding var year: Int
    @Binding var matureContent: String
    var showGenrePicker: Bool = true
    var showThemePicker: Bool = true
    var title: String? = nil
    var hasActiveFilters: Bool
    var onReset: () -> Void
    var onDone: () -> Void

    private var resolvedTitle: String {
        if let title, !title.isEmpty { return title }
        return PolarL10n.string("apple_library.filtersTitle", defaultValue: "Filters")
    }

    var body: some View {
        let viewing = ViewingLimit.active(for: model)
        NavigationStack {
            Form {
                Section {
                    Picker(L10n.Browse.sortBy, selection: $sort) {
                        ForEach(AnimeCatalogHelpers.sorts, id: \.id) { s in
                            Text(s.label).tag(s.id)
                        }
                    }
                } header: {
                    PolarGroupedSectionHeader(PolarL10n.string("apple_library.sortLabel", defaultValue: "Sort"))
                }
                .polarGroupedRow()

                Section {
                    if showGenrePicker {
                        Picker(PolarL10n.string("apple_library.animeGenreLabel", defaultValue: "Genre"), selection: $genre) {
                            Text(L10n.Browse.allGenres).tag("")
                            ForEach(AnimeCatalogHelpers.genres, id: \.self) { g in
                                Text(AnimeCatalogHelpers.genreLabel(g)).tag(g)
                            }
                        }
                    }
                    if showThemePicker {
                        Picker(PolarL10n.string("apple_library.animeThemeLabel", defaultValue: "Theme"), selection: $tag) {
                            Text(PolarL10n.string("apple_library.animeAnyTheme", defaultValue: "Any Theme")).tag("")
                            ForEach(AnimeCatalogHelpers.tags, id: \.self) { t in
                                Text(AnimeCatalogHelpers.tagLabel(t)).tag(t)
                            }
                        }
                    }
                    Picker(PolarL10n.string("apple_library.animeFormatLabel", defaultValue: "Format"), selection: $format) {
                        ForEach(AnimeCatalogHelpers.formats, id: \.id) { f in
                            Text(f.label).tag(f.id)
                        }
                    }
                    Picker(PolarL10n.string("apple_library.animeStatusLabel", defaultValue: "Status"), selection: $status) {
                        ForEach(AnimeCatalogHelpers.statuses, id: \.id) { s in
                            Text(s.label).tag(s.id)
                        }
                    }
                    Picker(PolarL10n.string("apple_library.animeSeasonLabel", defaultValue: "Season"), selection: $season) {
                        Text(PolarL10n.string("apple_library.animeAnySeason", defaultValue: "Any Season")).tag("")
                        ForEach(AnimeSeasonOption.allCases) { opt in
                            Text(opt.label).tag(opt.rawValue)
                        }
                    }
                    Picker(PolarL10n.string("apple_library.animeYearLabel", defaultValue: "Year"), selection: $year) {
                        Text(PolarL10n.string("apple_library.animeAnyYear", defaultValue: "Any Year")).tag(0)
                        ForEach(AnimeCatalogHelpers.archiveYears, id: \.self) { y in
                            Text(String(y)).tag(y)
                        }
                    }
                } header: {
                    PolarGroupedSectionHeader(
                        PolarL10n.string("apple_library.animeFilterCatalogHeader", defaultValue: "Filter Catalog")
                    )
                }
                .polarGroupedRow()

                if !viewing.isRestricted {
                    Section {
                        Picker(PolarL10n.string("apple_library.animeMatureLabel", defaultValue: "Mature (18+)"), selection: $matureContent) {
                            ForEach(AnimeCatalogHelpers.matureModes, id: \.id) { mode in
                                Text(mode.label).tag(mode.id)
                            }
                        }
                    } header: {
                        PolarGroupedSectionHeader(
                            PolarL10n.string("apple_library.animeContentHeader", defaultValue: "Content")
                        )
                    }
                    .polarGroupedRow()
                }

                if hasActiveFilters {
                    Section {
                        Button(
                            PolarL10n.string("apple_library.resetAllFilters", defaultValue: "Reset All Filters"),
                            role: .destructive
                        ) {
                            onReset()
                        }
                    }
                    .polarGroupedRow()
                }
            }
            .polarGroupedList()
            .navigationTitle(resolvedTitle)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(L10n.Common.done, action: onDone)
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
    }
}

// MARK: - Weekly Airing Schedule

/// Weekly Anime Airing Schedule powered by `PolarClient.animeSchedule` with local calendar-day bucketing
/// (aligned to UTC day windows in `crates/anime/src/catalog.rs`), dynamic midnight rollover,
/// live minute-by-minute countdowns, Today highlight, and My List filtering.
struct AnimeScheduleView: View {
    @Bindable var model: AppModel

    private enum SlotSelection: Hashable {
        case dayOffset(Int)
        case allWeek
    }

    private struct ScheduleSlotOption: Identifiable, Hashable {
        let selection: SlotSelection
        let date: Date?
        let topLabel: String
        let bottomLabel: String
        let heading: String
        let isToday: Bool

        var id: SlotSelection { selection }
    }

    @State private var currentDayStart: Date = Calendar.current.startOfDay(for: .now)
    @State private var timeZoneID: String = TimeZone.current.identifier
    @State private var selectedSlot: SlotSelection = .dayOffset(0)
    @State private var myListOnly = false
    @State private var allWeekItems: [AnimeCard] = []
    @State private var loading = true
    @State private var errorMessage: String?
    @State private var requestToken = 0
    @State private var loadedScopeKey = ""

    @State private var quickPlayingId: String?
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false

    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.polarToast) private var polarToast
    @Environment(\.polarL10n) private var polarL10n

    @AppStorage("polarity.prefs.animeTitles") private var animeTitles = "english"
    @AppStorage("polarity.prefs.animeScoreFormat") private var animeScoreFormat = "ten"
    @AppStorage("polarity.prefs.animeCardCountdown") private var animeCardCountdown = true
    @AppStorage(AnimeCatalogHelpers.matureContentStorageKey) private var matureContent = "show"

    init(model: AppModel) {
        self.model = model
    }

    private var isRegular: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var isCompactHeight: Bool {
        verticalSizeClass == .compact
    }

    private var horizontalGutter: CGFloat {
        isRegular ? 26 : PolarSpacing.md
    }

    private var effectiveMatureMode: String {
        AnimeCatalogHelpers.effectiveMatureMode(
            stored: matureContent,
            viewingLimit: ViewingLimit.active(for: model)
        )
    }

    /// Recomputed dynamically from `currentDayStart` so day tabs never go stale across midnight or timezone changes.
    private var daySlots: [ScheduleSlotOption] {
        let calendar = Calendar.current
        var slots: [ScheduleSlotOption] = []
        slots.reserveCapacity(8)
        for offset in 0..<7 {
            let date = calendar.date(byAdding: .day, value: offset, to: currentDayStart) ?? currentDayStart
            let top: String = switch offset {
            case 0: PolarL10n.string("apple_library.today", defaultValue: "Today")
            case 1: PolarL10n.string("apple_library.tomorrowShort", defaultValue: "Tmrw")
            default: AnimeCatalogHelpers.shortWeekday(for: date)
            }
            slots.append(
                ScheduleSlotOption(
                    selection: .dayOffset(offset),
                    date: date,
                    topLabel: top,
                    bottomLabel: AnimeCatalogHelpers.shortMonthDay(for: date),
                    heading: AnimeCatalogHelpers.fullDayHeading(for: date, dayOffset: offset),
                    isToday: offset == 0
                )
            )
        }
        slots.append(
            ScheduleSlotOption(
                selection: .allWeek,
                date: nil,
                topLabel: PolarL10n.string("apple_library.animeScheduleSevenDays", defaultValue: "7 Days"),
                bottomLabel: PolarL10n.string("apple_library.filterAll", defaultValue: "All"),
                heading: PolarL10n.string("apple_library.animeScheduleNextSevenDays", defaultValue: "Next 7 Days"),
                isToday: false
            )
        )
        return slots
    }

    private var activeSlot: ScheduleSlotOption {
        daySlots.first(where: { $0.selection == selectedSlot }) ?? daySlots[0]
    }

    private var trackedIDs: Set<String> {
        model.libraryIDs.union(model.continueWatchingMetaIDs)
    }

    /// Buckets the fetched weekly schedule strictly by local `Calendar.current` day to prevent UTC-vs-Local mismatch.
    private var slotItems: [AnimeCard] {
        let calendar = Calendar.current
        let matureFiltered = AnimeCatalogHelpers.filterMature(allWeekItems, mode: effectiveMatureMode)
        let bucketed: [AnimeCard]
        switch activeSlot.selection {
        case .dayOffset:
            if let slotDate = activeSlot.date {
                let matching = matureFiltered.filter { item in
                    guard let airingAt = item.airingAt else { return false }
                    let airDate = Date(timeIntervalSince1970: TimeInterval(airingAt))
                    return calendar.isDate(airDate, inSameDayAs: slotDate)
                }
                bucketed = AnimeCatalogHelpers.deduplicated(matching)
            } else {
                bucketed = []
            }
        case .allWeek:
            let startUnix = UInt64(max(0, floor(currentDayStart.timeIntervalSince1970)))
            let weekEnd = calendar.date(byAdding: .day, value: 7, to: currentDayStart)
                ?? currentDayStart.addingTimeInterval(7 * 86_400)
            let endUnix = UInt64(max(Double(startUnix), floor(weekEnd.timeIntervalSince1970)))
            bucketed = matureFiltered.filter { item in
                guard let airingAt = item.airingAt else { return false }
                return airingAt >= startUnix && airingAt < endUnix
            }
        }
        return bucketed.sorted { ($0.airingAt ?? UInt64.max) < ($1.airingAt ?? UInt64.max) }
    }

    private var displayedItems: [AnimeCard] {
        let items = slotItems
        guard myListOnly else { return items }
        let tracked = trackedIDs
        return items.filter { tracked.contains($0.id) }
    }

    private var localTimeZoneLabel: String {
        TimeZone.current.abbreviation() ?? PolarL10n.string("apple_library.localTimeFallback", defaultValue: "Local")
    }

    private var profileScopeKey: String {
        "\(BrowseSessionScope.browseScopeKey(model: model))|\(model.settings.tmdbAnimeCatalogs)"
    }

    private var scheduleTaskKey: String {
        let dayEpoch = Int(currentDayStart.timeIntervalSince1970)
        return "\(model.client != nil)|\(dayEpoch)|\(timeZoneID)|\(profileScopeKey)"
    }

    var body: some View {
        let scopeMatches = loadedScopeKey == profileScopeKey
        let activeAllWeekItems = scopeMatches ? allWeekItems : []
        let activeLoading = scopeMatches ? loading : true
        let activeError = scopeMatches ? errorMessage : nil

        VStack(spacing: 0) {
            daySelectorBar
            scheduleSubheader

            ScrollView {
                ZStack(alignment: .top) {
                    if activeLoading && activeAllWeekItems.isEmpty {
                        scheduleSkeletonList
                            .transition(.opacity)
                    } else if let activeError, activeAllWeekItems.isEmpty {
                        PolarErrorState(
                            title: PolarL10n.string("apple_library.animeScheduleLoadErrorTitle", defaultValue: "Couldn't Load Schedule"),
                            message: activeError,
                            icon: "calendar.badge.exclamationmark",
                            onRetry: { Task { await loadSchedule() } }
                        )
                        .padding(.top, 48)
                        .transition(.opacity)
                    } else if displayedItems.isEmpty {
                        PolarEmptyState(
                            icon: "calendar",
                            title: myListOnly
                                ? PolarL10n.string(
                                    "apple_library.animeScheduleMyListEmptyTitle",
                                    defaultValue: "No My List Anime Airing"
                                )
                                : PolarL10n.string("apple_library.animeScheduleEmptyTitle", defaultValue: "Nothing Scheduled"),
                            message: myListOnly
                                ? PolarL10n.string(
                                    "apple_library.animeScheduleMyListEmptyMessage",
                                    defaultValue: "None of your My List or Continue Watching anime air on this day."
                                )
                                : PolarL10n.string(
                                    "apple_library.animeScheduleEmptyMessage",
                                    defaultValue: "No airing episodes listed for this day."
                                ),
                            actionTitle: myListOnly
                                ? PolarL10n.string("apple_library.animeScheduleShowAllAiring", defaultValue: "Show All Airing")
                                : nil,
                            actionIcon: "calendar",
                            action: myListOnly ? { myListOnly = false } : nil
                        )
                        .padding(.top, 48)
                        .transition(.opacity)
                    } else {
                        TimelineView(.periodic(from: .now, by: 60)) { context in
                            scheduleItemsLayout(now: context.date)
                                .onChange(of: Calendar.current.startOfDay(for: context.date)) { _, newDayStart in
                                    syncDayClock(now: context.date, newDayStart: newDayStart)
                                }
                        }
                        .transition(.opacity)
                    }
                }
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: activeLoading && activeAllWeekItems.isEmpty)
            }
            .polarImmediateScrollTouches()
            .refreshable {
                syncDayClock(now: .now)
                await loadSchedule()
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(PolarL10n.string("apple_library.animeAiringSchedule", defaultValue: "Airing Schedule"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                        myListOnly.toggle()
                    }
                } label: {
                    Image(systemName: myListOnly ? "bookmark.fill" : "bookmark")
                        .font(.polar(18, weight: .regular, relativeTo: .body))
                        .foregroundStyle(PolarColors.ink)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(
                    myListOnly
                        ? PolarL10n.string(
                            "apple_library.animeScheduleShowingMyListA11y",
                            defaultValue: "Showing My List only. Tap to show all."
                        )
                        : PolarL10n.string("apple_library.animeScheduleFilterMyListA11y", defaultValue: "Filter by My List")
                )
                .accessibilityAddTraits(myListOnly ? .isSelected : [])
            }
        }
        .fullScreenCover(item: $quickPlayRequest, onDismiss: {
            if openSettingsAfterSourcesDismiss {
                openSettingsAfterSourcesDismiss = false
                model.showingSettings = true
            }
        }) { request in
            SourcesOverlayView(
                request: request,
                model: model,
                onRequestSettings: { openSettingsAfterSourcesDismiss = true }
            )
            .polarityPreferences(model.settings)
            .environment(\.polarToast, polarToast)
        }
        .sensoryFeedback(.selection, trigger: selectedSlot)
        .sensoryFeedback(.selection, trigger: myListOnly)
        .task(id: scheduleTaskKey) {
            await loadSchedule()
        }
        .onReceive(NotificationCenter.default.publisher(for: .NSCalendarDayChanged)) { _ in
            syncDayClock(now: .now)
        }
        .onReceive(NotificationCenter.default.publisher(for: .NSSystemTimeZoneDidChange)) { _ in
            syncDayClock(now: .now)
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active {
                syncDayClock(now: .now)
            }
        }
    }

    @ViewBuilder
    private func scheduleItemsLayout(now: Date) -> some View {
        let items = displayedItems
        if isRegular || isCompactHeight {
            LazyVGrid(
                columns: [GridItem(.adaptive(minimum: isRegular ? 340 : 320), spacing: 12)],
                spacing: 12
            ) {
                ForEach(items, id: \.scheduleSlotKey) { item in
                    scheduleRow(item: item, now: now)
                }
            }
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, PolarSpacing.sm)
        } else {
            LazyVStack(spacing: 10) {
                ForEach(items, id: \.scheduleSlotKey) { item in
                    scheduleRow(item: item, now: now)
                }
            }
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, PolarSpacing.sm)
        }
    }

    private func syncDayClock(now: Date, newDayStart: Date? = nil) {
        let nextDay = newDayStart ?? Calendar.current.startOfDay(for: now)
        let nextTZ = TimeZone.current.identifier
        if nextDay != currentDayStart {
            currentDayStart = nextDay
        }
        if nextTZ != timeZoneID {
            timeZoneID = nextTZ
        }
    }

    private var daySelectorBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(daySlots) { slot in
                    let isSelected = slot.selection == selectedSlot
                    let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            selectedSlot = slot.selection
                        }
                    } label: {
                        VStack(spacing: 3) {
                            HStack(spacing: 4) {
                                Text(slot.topLabel)
                                    .font(.polar(12.5, weight: .bold, relativeTo: .caption))
                                if slot.isToday {
                                    Circle()
                                        .fill(PolarColors.ink)
                                        .frame(width: 5, height: 5)
                                }
                            }
                            Text(slot.bottomLabel)
                                .font(.polar(11, weight: .medium, relativeTo: .caption2).monospacedDigit())
                                .foregroundStyle(isSelected ? PolarColors.ink.opacity(0.85) : PolarColors.inkSecondary)
                        }
                        .foregroundStyle(isSelected ? PolarColors.ink : PolarColors.inkSecondary)
                        .padding(.horizontal, isCompactHeight ? 11 : 14)
                        .padding(.vertical, isCompactHeight ? 6 : 8)
                        .frame(minWidth: isCompactHeight ? 58 : 66, minHeight: isCompactHeight ? 44 : 48)
                        .background(
                            isSelected ? PolarColors.ink.opacity(0.24) : PolarColors.ink.opacity(0.16),
                            in: shape
                        )
                        .overlay(
                            shape.strokeBorder(
                                LinearGradient(
                                    colors: [PolarColors.ink.opacity(isSelected ? 0.22 : 0.16), .clear],
                                    startPoint: .top,
                                    endPoint: UnitPoint(x: 0.5, y: 0.35)
                                ),
                                lineWidth: 0.75
                            )
                        )
                        .overlay(
                            shape.strokeBorder(
                                isSelected
                                    ? PolarColors.ink.opacity(0.60)
                                    : (slot.isToday ? PolarColors.ink.opacity(0.32) : PolarColors.ink.opacity(0.13)),
                                lineWidth: isSelected ? 1.2 : 1
                            )
                        )
                        .contentShape(shape)
                    }
                    .buttonStyle(PolarChipPressStyle())
                    .accessibilityLabel(
                        slot.isToday
                            ? PolarL10n.format(
                                "apple_library.animeScheduleSlotTodayA11y",
                                defaultValue: "%1$@, Today",
                                slot.heading
                            )
                            : slot.heading
                    )
                    .accessibilityAddTraits(isSelected ? .isSelected : [])
                }
            }
            .padding(.horizontal, horizontalGutter)
            .padding(.vertical, PolarSpacing.xs)
        }
        .polarImmediateScrollTouches()
        .id(polarL10n.layoutDirection)
    }

    private var scheduleSubheader: some View {
        let isReady = loadedScopeKey == profileScopeKey && !loading
        return HStack(spacing: 8) {
            Text(activeSlot.heading)
                .polarText(.headline)
                .foregroundStyle(PolarColors.ink)

            Spacer()

            HStack(spacing: 4) {
                Image(systemName: "clock")
                    .font(.polar(10, weight: .semibold, relativeTo: .caption2))
                Text("\(localTimeZoneLabel)\(isReady ? " · \(PolarL10n.shared.formatNumber(displayedItems.count))" : "")")
                    .font(.polar(11, weight: .medium, relativeTo: .caption2).monospacedDigit())
            }
            .foregroundStyle(PolarColors.inkSecondary)
        }
        .padding(.horizontal, horizontalGutter)
        .padding(.top, 4)
        .padding(.bottom, 6)
    }

    private var scheduleSkeletonList: some View {
        LazyVStack(spacing: 10) {
            ForEach(0..<7, id: \.self) { row in
                let base = row * 5
                HStack(spacing: 12) {
                    PolarSkeleton(cornerRadius: 0, staggerIndex: base)
                        .frame(width: 58, height: 18)
                    PolarSkeleton(cornerRadius: 0, staggerIndex: base + 1)
                        .frame(width: 54, height: 81)
                    VStack(alignment: .leading, spacing: 8) {
                        PolarSkeleton(cornerRadius: 0, staggerIndex: base + 2)
                            .frame(height: 15)
                        PolarSkeleton(cornerRadius: 0, staggerIndex: base + 3)
                            .frame(width: 120, height: 12)
                    }
                    Spacer()
                    PolarSkeleton(cornerRadius: 0, staggerIndex: base + 4)
                        .frame(width: 62, height: 24)
                }
                .padding(10)
                .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            }
        }
        .padding(.horizontal, horizontalGutter)
        .padding(.vertical, PolarSpacing.sm)
        .accessibilityHidden(true)
    }

    private func scheduleRow(item: AnimeCard, now: Date) -> some View {
        AnimeScheduleRowLeaf(
            item: item,
            now: now,
            isAllWeek: activeSlot.selection == .allWeek,
            model: model,
            animeTitles: animeTitles,
            animeScoreFormat: animeScoreFormat,
            animeCardCountdown: animeCardCountdown,
            effectiveMatureMode: effectiveMatureMode,
            metaSummary: scheduleMetaSummary(item),
            onQuickPlay: { displayCard in
                Task { await quickPlay(item, card: displayCard) }
            }
        )
    }

    private func scheduleMetaSummary(_ item: AnimeCard) -> String? {
        var parts: [String] = []
        if let label = AnimeCatalogHelpers.localizedSeasonLabel(item.seasonLabel) {
            parts.append(label)
        } else if item.format?.uppercased() != "TV", let fmt = AnimeCatalogHelpers.formatLabel(item.format) {
            parts.append(fmt)
        }
        if let episodes = item.episodes, episodes > 0 {
            parts.append(
                PolarL10n.format("apple_library.episodesShortCount", defaultValue: "%1$lld eps", Int64(episodes))
            )
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func quickPlay(_ item: AnimeCard, card: Card) async {
        guard quickPlayingId == nil else { return }
        quickPlayingId = item.id
        defer { quickPlayingId = nil }
        if let req = await AnimeCatalogHelpers.quickPlayRequest(
            for: item,
            card: card,
            model: model,
            toast: polarToast
        ) {
            quickPlayRequest = req
        }
    }

    private func loadSchedule() async {
        let scope = profileScopeKey
        if loadedScopeKey != scope {
            allWeekItems = []
            errorMessage = nil
            loading = true
            loadedScopeKey = scope
        }
        guard let client = model.client else {
            if model.isBootstrapping {
                loading = allWeekItems.isEmpty
                errorMessage = nil
                return
            }
            loading = false
            errorMessage = PolarL10n.string("apple_library.coreUnavailable", defaultValue: "Polarity core is unavailable.")
            return
        }
        requestToken += 1
        let token = requestToken
        loading = true
        errorMessage = nil
        do {
            let fetched = try await AnimeCatalogHelpers.fetchWeeklySchedule(client: client, now: .now)
            guard token == requestToken, !Task.isCancelled else { return }
            let viewing = ViewingLimit.active(for: model)
            let allowed = await ViewingLimitCertificationResolver.shared.filterAnime(
                fetched,
                limit: viewing,
                client: client
            )
            guard token == requestToken, !Task.isCancelled else { return }
            allWeekItems = allowed
            errorMessage = nil
            let prefetchURLs = allowed.prefix(12).compactMap { $0.poster ?? $0.posterFallback ?? $0.background }
            if !prefetchURLs.isEmpty {
                await ImagePipeline.shared.prefetch(urls: prefetchURLs, maxPixelSize: 640)
            }
        } catch is CancellationError {
            return
        } catch {
            guard token == requestToken, !Task.isCancelled else { return }
            if allWeekItems.isEmpty {
                errorMessage = error.localizedDescription
            }
        }
        if token == requestToken {
            loading = false
        }
    }
}

private struct AnimeScheduleRowLeaf: View {
    let item: AnimeCard
    let now: Date
    let isAllWeek: Bool
    @Bindable var model: AppModel
    let animeTitles: String
    let animeScoreFormat: String
    let animeCardCountdown: Bool
    let effectiveMatureMode: String
    let metaSummary: String?
    let onQuickPlay: (Card) -> Void

    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    var body: some View {
        let left = item.airingAt.map { AnimeCatalogHelpers.secondsUntil($0, now: now) }
        let isAired = (left ?? 1) <= 0
        let isImminent = !isAired && (left ?? Int.max) <= 3600
        let localTime = item.airingAt.map(AnimeCatalogHelpers.localClockTime)
            ?? PolarL10n.string("apple_library.tba", defaultValue: "TBA")
        let isSaved = model.isSaved(item.id)
        let displayCard = AnimeCatalogHelpers.card(for: item, titlePreference: animeTitles, scoreFormat: animeScoreFormat)
        let titleText = AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles)
        let blurMature = AnimeCatalogHelpers.shouldBlurMature(item, mode: effectiveMatureMode)

        TitleDrawerButton(
            card: displayCard,
            anime: item,
            imageURL: item.poster ?? item.posterFallback ?? item.background,
            cornerRadius: PolarRadii.poster,
            accessibilityLabel: AnimeCatalogHelpers.cardAccessibilityLabel(
                for: item,
                includeAiring: true,
                now: now,
                titlePreference: animeTitles,
                scoreFormat: animeScoreFormat,
                showCountdown: animeCardCountdown,
                showRatings: cardStyle.ratingsShown,
                isSaved: isSaved
            )
        ) {
            Group {
                if dynamicTypeSize.isAccessibilitySize {
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(alignment: .center, spacing: 8) {
                            HStack(spacing: 6) {
                                Text(localTime)
                                    .font(.polar(12, weight: .bold, relativeTo: .caption).monospacedDigit())
                                    .foregroundStyle(isAired ? PolarColors.inkTertiary : PolarColors.ink)
                                    .lineLimit(1)
                                    .minimumScaleFactor(0.85)
                                if isAllWeek, let airingAt = item.airingAt {
                                    Text(AnimeCatalogHelpers.shortWeekday(for: Date(timeIntervalSince1970: TimeInterval(airingAt))))
                                        .font(.polar(11, weight: .medium, relativeTo: .caption2))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .lineLimit(1)
                                }
                            }
                            Spacer(minLength: 6)
                            if let airingAt = item.airingAt, isAired || animeCardCountdown {
                                countdownBadge(airingAt: airingAt, now: now, isAired: isAired, isImminent: isImminent)
                            }
                        }

                        HStack(alignment: .top, spacing: 12) {
                            schedulePosterThumbnail(isSaved: isSaved, blurMature: blurMature)
                            scheduleInfoColumn(titleText: titleText)
                        }
                    }
                } else {
                    HStack(spacing: 12) {
                        VStack(alignment: .trailing, spacing: 2) {
                            Text(localTime)
                                .font(.polar(12, weight: .bold, relativeTo: .caption).monospacedDigit())
                                .foregroundStyle(isAired ? PolarColors.inkTertiary : PolarColors.ink)
                                .lineLimit(1)
                                .minimumScaleFactor(0.85)
                            if isAllWeek, let airingAt = item.airingAt {
                                Text(AnimeCatalogHelpers.shortWeekday(for: Date(timeIntervalSince1970: TimeInterval(airingAt))))
                                    .font(.polar(11, weight: .medium, relativeTo: .caption2))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .lineLimit(1)
                            }
                        }
                        .frame(minWidth: 58, alignment: .trailing)

                        schedulePosterThumbnail(isSaved: isSaved, blurMature: blurMature)
                        scheduleInfoColumn(titleText: titleText)

                        if let airingAt = item.airingAt, isAired || animeCardCountdown {
                            countdownBadge(airingAt: airingAt, now: now, isAired: isAired, isImminent: isImminent)
                        }
                    }
                }
            }
            .padding(10)
            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                    .strokeBorder(isImminent ? PolarColors.hairlineStrong : PolarColors.hairline, lineWidth: isImminent ? 1 : 0.5)
            )
            .opacity(isAired ? 0.78 : 1.0)
        }
        .contextMenu {
            AnimeCardContextMenu(
                item: item,
                displayCard: displayCard,
                model: model,
                onQuickPlay: {
                    onQuickPlay(displayCard)
                }
            )
        }
        .accessibilityHint(PolarL10n.string("apple_library.opensAnimeDetailsHint", defaultValue: "Opens anime details"))
    }

    private func schedulePosterThumbnail(isSaved: Bool, blurMature: Bool) -> some View {
        ZStack(alignment: .topTrailing) {
            PolarImage(
                url: item.poster ?? item.posterFallback ?? item.background,
                fallbackURL: item.posterFallback,
                maxPixelSize: 220
            )
            .aspectRatio(2.0 / 3.0, contentMode: .fill)
            .frame(width: 54, height: 81)
            .overlay {
                if blurMature {
                    AnimeMatureCoverOverlay(compact: true)
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
            )
            .drawerArt(cornerRadius: PolarRadii.poster)

            if isSaved {
                Image(systemName: "bookmark.fill")
                    .font(.polar(8, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.onArtworkInk)
                    .padding(4)
                    .background(PolarColors.onArtworkScrim, in: Circle())
                    .padding(3)
                    .accessibilityHidden(true)
            }
        }
    }

    private func scheduleInfoColumn(titleText: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(titleText)
                .polarText(.headline)
                .foregroundStyle(PolarColors.ink)
                .lineLimit(dynamicTypeSize.isAccessibilitySize ? 3 : 2)
                .multilineTextAlignment(.leading)

            HStack(spacing: 6) {
                if let ep = item.airingEpisode {
                    Text(PolarL10n.format("apple_library.episodeShort", defaultValue: "Ep %1$lld", Int64(ep)))
                        .font(.polar(12, weight: .bold, relativeTo: .caption).monospacedDigit())
                        .foregroundStyle(PolarColors.ink)
                }
                if let metaSummary {
                    Text(metaSummary)
                        .font(.polar(11, weight: .medium, relativeTo: .caption2).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                }
            }

            if cardStyle.ratingsShown, let formattedScore = AnimeCatalogHelpers.formatScore(item.score, format: animeScoreFormat) {
                PolarInlineRating(rating: formattedScore)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func countdownBadge(airingAt: UInt64, now: Date, isAired: Bool, isImminent: Bool) -> some View {
        let label: String = if isAired {
            PolarL10n.string("apple_library.aired", defaultValue: "Aired")
        } else {
            PolarL10n.format(
                "apple_library.inCountdown",
                defaultValue: "in %1$@",
                AnimeCatalogHelpers.countdownString(until: airingAt, now: now)
            )
        }
        return Text(label)
            .font(.polar(11, weight: .bold, relativeTo: .caption2).monospacedDigit())
            .foregroundStyle(
                isImminent ? PolarColors.pillInk : (isAired ? PolarColors.inkTertiary : PolarColors.ink)
            )
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .background(
                isImminent ? PolarColors.pillLight : PolarColors.surfaceElevated,
                in: Capsule()
            )
            .overlay(
                Capsule()
                    .strokeBorder(isImminent ? Color.clear : PolarColors.hairline, lineWidth: 0.5)
            )
            .fixedSize(horizontal: true, vertical: false)
    }
}

private extension AnimeCard {
    var scheduleSlotKey: String {
        "\(id):\(airingAt ?? 0)"
    }
}
