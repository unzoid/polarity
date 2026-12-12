import Darwin
import PolarKit
import SwiftUI
import UIKit

/// Filler and recap marks for one season's episode numbers (Settings → Anime can skip fillers).
struct EpisodeFlagSet: Equatable {
    var filler: Set<UInt32> = []
    var recap: Set<UInt32> = []
    var isEmpty: Bool { filler.isEmpty && recap.isEmpty }
}

/// The three ways a season lists (`useEpisodeLayout`): side by side, listed, and the compact numbered grid
/// (desk/EpisodeGrid.tsx) for long runs.
enum EpisodeLayoutChoice: String, CaseIterable {
    case row
    case list
    case grid
}

/// How episodes are numbered and ordered in the season shelf.
enum EpisodeOrderChoice: String, CaseIterable, Identifiable {
    case aired = "Aired Order"
    case absolute = "Absolute Order"
    var id: String { rawValue }
}

/// Thread-safe cached date parsers so scrolling 100+ episode seasons never allocates formatters per cell.
private enum EpisodeDateCache {
    private static let lock = NSLock()
    private static let maxCacheEntries = 8192
    nonisolated(unsafe) private static let isoFractional: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()
    nonisolated(unsafe) private static let isoBasic: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f
    }()
    private static let dayOnly: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(secondsFromGMT: 0)
        f.dateFormat = "yyyy-MM-dd"
        return f
    }()
    nonisolated(unsafe) private static var parsedCache: [String: Date?] = [:]
    nonisolated(unsafe) private static var cacheOrder: [String] = []

    @inline(__always)
    private static func parse2(_ b0: UInt8, _ b1: UInt8) -> Int? {
        guard b0 >= 48, b0 <= 57, b1 >= 48, b1 <= 57 else { return nil }
        return Int(b0 - 48) * 10 + Int(b1 - 48)
    }

    @inline(__always)
    private static func parse4(_ b0: UInt8, _ b1: UInt8, _ b2: UInt8, _ b3: UInt8) -> Int? {
        guard let hi = parse2(b0, b1), let lo = parse2(b2, b3) else { return nil }
        return hi * 100 + lo
    }

    @inline(__always)
    private static func maxDaysInMonth(year: Int, month: Int) -> Int {
        switch month {
        case 1, 3, 5, 7, 8, 10, 12: return 31
        case 4, 6, 9, 11: return 30
        case 2:
            let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
            return leap ? 29 : 28
        default: return 0
        }
    }

    /// Zero-allocation ASCII integer parser for standard `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM:SSZ`,
    /// `YYYY-MM-DDTHH:MM:SS.fffZ`, and `YYYY-MM-DDTHH:MM:SS±HH:MM` timestamps using `timegm`.
    private static func fastParseISO(_ raw: String) -> Date? {
        var copy = raw
        return copy.withUTF8 { buf -> Date? in
            let count = buf.count
            guard count >= 10, buf[4] == 45, buf[7] == 45 else { return nil }
            guard let year = parse4(buf[0], buf[1], buf[2], buf[3]),
                  year >= 1900, year <= 9999,
                  let month = parse2(buf[5], buf[6]),
                  month >= 1, month <= 12,
                  let day = parse2(buf[8], buf[9]),
                  day >= 1, day <= maxDaysInMonth(year: year, month: month) else {
                return nil
            }

            var hour = 0
            var minute = 0
            var second = 0
            var frac = 0.0
            var tzOffset = 0

            if count > 10 {
                guard count >= 20,
                      (buf[10] == 84 || buf[10] == 116),
                      buf[13] == 58, buf[16] == 58,
                      let h = parse2(buf[11], buf[12]), h <= 23,
                      let m = parse2(buf[14], buf[15]), m <= 59,
                      let s = parse2(buf[17], buf[18]), s <= 59 else {
                    return nil
                }
                hour = h
                minute = m
                second = s

                var idx = 19
                if idx < count && buf[idx] == 46 { // '.'
                    idx += 1
                    var digits = 0
                    var scale = 0.1
                    while idx < count, buf[idx] >= 48, buf[idx] <= 57 {
                        if digits < 9 {
                            frac += Double(buf[idx] - 48) * scale
                            scale *= 0.1
                        }
                        digits += 1
                        idx += 1
                    }
                    guard digits > 0 else { return nil }
                }

                guard idx < count else { return nil }
                let tzByte = buf[idx]
                if (tzByte == 90 || tzByte == 122) && idx + 1 == count { // 'Z' or 'z'
                    tzOffset = 0
                } else if tzByte == 43 || tzByte == 45 { // '+' or '-'
                    let sign = tzByte == 43 ? 1 : -1
                    let rem = count - idx
                    if rem == 6 && buf[idx + 3] == 58,
                       let tzH = parse2(buf[idx + 1], buf[idx + 2]), tzH <= 23,
                       let tzM = parse2(buf[idx + 4], buf[idx + 5]), tzM <= 59 {
                        tzOffset = sign * (tzH * 3600 + tzM * 60)
                    } else if rem == 5,
                              let tzH = parse2(buf[idx + 1], buf[idx + 2]), tzH <= 23,
                              let tzM = parse2(buf[idx + 3], buf[idx + 4]), tzM <= 59 {
                        tzOffset = sign * (tzH * 3600 + tzM * 60)
                    } else {
                        return nil
                    }
                } else {
                    return nil
                }
            }

            var t = tm()
            t.tm_year = Int32(year - 1900)
            t.tm_mon = Int32(month - 1)
            t.tm_mday = Int32(day)
            t.tm_hour = Int32(hour)
            t.tm_min = Int32(minute)
            t.tm_sec = Int32(second)
            let epoch = timegm(&t)
            return Date(timeIntervalSince1970: Double(epoch - tzOffset) + frac)
        }
    }

    static func parse(_ raw: String) -> Date? {
        lock.lock()
        if let hit = parsedCache[raw] {
            lock.unlock()
            return hit
        }
        lock.unlock()

        let fast = fastParseISO(raw)

        lock.lock()
        defer { lock.unlock() }
        if let hit = parsedCache[raw] {
            return hit
        }
        let parsed: Date? = fast
            ?? isoFractional.date(from: raw)
            ?? isoBasic.date(from: raw)
            ?? dayOnly.date(from: String(raw.prefix(10)))
        if parsedCache.count >= maxCacheEntries {
            let evictCount = maxCacheEntries / 4
            for key in cacheOrder.prefix(evictCount) {
                parsedCache.removeValue(forKey: key)
            }
            cacheOrder.removeFirst(min(evictCount, cacheOrder.count))
        }
        if parsedCache.index(forKey: raw) == nil {
            cacheOrder.append(raw)
        }
        parsedCache[raw] = parsed
        return parsed
    }
}

/// Where an episode stands: out yet (openable a week before its date, #143), how far along, watched.
struct EpisodeState {
    let unreleased: Bool
    let soon: Bool
    let fraction: Double
    let releaseDate: Date?
    let watchedAt: Double

    var watched: Bool { fraction >= watchedAt }
    var inProgress: Bool { fraction > 0 && !watched }

    init(_ ep: Episode, progress: Resume?, now: Date = Date()) {
        let date = ep.released.flatMap(EpisodeDateCache.parse)
        releaseDate = date
        watchedAt = PolarWatched.threshold
        if let date {
            unreleased = date.timeIntervalSince(now) > 7 * 86_400
            soon = !unreleased && date > now
        } else {
            unreleased = false
            soon = false
        }
        if let progress, progress.duration > 0 {
            fraction = min(1, max(0, progress.position / progress.duration))
        } else {
            fraction = 0
        }
    }

    private enum LocalizedDateFormatterCache {
        private static let lock = NSLock()
        nonisolated(unsafe) private static var shortByLocale: [String: DateFormatter] = [:]
        nonisolated(unsafe) private static var fullByLocale: [String: DateFormatter] = [:]

        static func activeLocale() -> Locale {
            if Thread.isMainThread {
                return MainActor.assumeIsolated { PolarL10n.shared.locale }
            }
            return .current
        }

        static func shortFormatter(for locale: Locale) -> DateFormatter {
            let id = locale.identifier
            lock.lock()
            defer { lock.unlock() }
            if let cached = shortByLocale[id] { return cached }
            let f = DateFormatter()
            f.locale = locale
            f.setLocalizedDateFormatFromTemplate("MMM d")
            shortByLocale[id] = f
            return f
        }

        static func fullFormatter(for locale: Locale) -> DateFormatter {
            let id = locale.identifier
            lock.lock()
            defer { lock.unlock() }
            if let cached = fullByLocale[id] { return cached }
            let f = DateFormatter()
            f.locale = locale
            f.setLocalizedDateFormatFromTemplate("d MMM yyyy")
            fullByLocale[id] = f
            return f
        }
    }

    static func formatShortDate(_ date: Date) -> String {
        let locale = LocalizedDateFormatterCache.activeLocale()
        return LocalizedDateFormatterCache.shortFormatter(for: locale).string(from: date)
    }

    static func formatFullDate(_ date: Date) -> String {
        let locale = LocalizedDateFormatterCache.activeLocale()
        return LocalizedDateFormatterCache.fullFormatter(for: locale).string(from: date)
    }
}

/// The episode-rating colour scale (`--rating-*` in tokens.css, steps in lib/library/episodeRatings.ts),
/// tuned per colour scheme so every tile fill + ink pair meets WCAG AA (>= 4.5:1) in both Dark & Light Mode.
enum RatingScale {
    private static func adaptive(dark: UInt32, light: UInt32) -> Color {
        Color(UIColor { traits in
            let hex = traits.userInterfaceStyle == .light ? light : dark
            return UIColor(
                red: CGFloat((hex >> 16) & 0xFF) / 255.0,
                green: CGFloat((hex >> 8) & 0xFF) / 255.0,
                blue: CGFloat(hex & 0xFF) / 255.0,
                alpha: 1.0
            )
        })
    }

    private struct StepSpec {
        let min: Double
        let labelKey: String
        let labelDefault: String
        let fill: Color
        let ink: Color
        let border: Color

        var localizedLabel: String {
            PolarL10n.string(labelKey, defaultValue: labelDefault)
        }
    }

    private static let specs: [StepSpec] = [
        StepSpec(
            min: 0,
            labelKey: "apple_detail.ratingTierBad",
            labelDefault: "Bad",
            fill: adaptive(dark: 0x6C3FA3, light: 0x643799),
            ink: .white,
            border: adaptive(dark: 0x6C3FA3, light: 0x643799)
        ),
        StepSpec(
            min: 5,
            labelKey: "apple_detail.ratingTierPoor",
            labelDefault: "Poor",
            fill: adaptive(dark: 0xC9382E, light: 0xC43229),
            ink: .white,
            border: adaptive(dark: 0xC9382E, light: 0xC43229)
        ),
        StepSpec(
            min: 6,
            labelKey: "apple_detail.ratingTierMixed",
            labelDefault: "Mixed",
            fill: adaptive(dark: 0xF0961C, light: 0xE68A12),
            ink: Color(hex: 0x111111),
            border: adaptive(dark: 0xF0961C, light: 0xB86600)
        ),
        StepSpec(
            min: 7,
            labelKey: "apple_detail.ratingTierGood",
            labelDefault: "Good",
            fill: adaptive(dark: 0xF2CF3C, light: 0xE8C22A),
            ink: Color(hex: 0x111111),
            border: adaptive(dark: 0xF2CF3C, light: 0x9E7600)
        ),
        StepSpec(
            min: 8,
            labelKey: "apple_detail.ratingTierGreat",
            labelDefault: "Great",
            fill: adaptive(dark: 0x2BB05B, light: 0x1E8744),
            ink: adaptive(dark: 0x0B0B0B, light: 0xFFFFFF),
            border: adaptive(dark: 0x2BB05B, light: 0x1E8744)
        ),
        StepSpec(
            min: 9,
            labelKey: "apple_detail.ratingTierExcellent",
            labelDefault: "Excellent",
            fill: adaptive(dark: 0x18703F, light: 0x146136),
            ink: .white,
            border: adaptive(dark: 0x18703F, light: 0x146136)
        ),
        StepSpec(
            min: 9.7,
            labelKey: "apple_detail.ratingTierMasterpiece",
            labelDefault: "Masterpiece",
            fill: adaptive(dark: 0x1E9BF0, light: 0x0E73BD),
            ink: adaptive(dark: 0x0B0B0B, light: 0xFFFFFF),
            border: adaptive(dark: 0x1E9BF0, light: 0x0E73BD)
        ),
    ]

    static var steps: [(min: Double, label: String, color: Color)] {
        specs.map { ($0.min, $0.localizedLabel, $0.fill) }
    }

    static func step(_ rating: Double) -> Int {
        var at = 0
        for (i, s) in specs.enumerated() where rating >= s.min { at = i }
        return at
    }

    static func fill(_ rating: Double) -> Color { specs[step(rating)].fill }

    /// WCAG-safe foreground ink paired with `fill(_:)` for both Dark and Light color schemes.
    static func ink(_ rating: Double) -> Color { specs[step(rating)].ink }

    /// WCAG-safe stroke colour for outlined average badges in both Dark and Light Mode.
    static func border(_ rating: Double) -> Color { specs[step(rating)].border }

    static func format(_ rating: Double) -> String { String(format: "%.1f", (rating * 10).rounded() / 10) }
}

extension Color {
    init(hex: UInt32) {
        self.init(
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255
        )
    }
}

struct EpisodeChunkGroup: Identifiable, Equatable {
    /// `1..K` for regular 100-episode chunks; `0` for Specials (`season == 0`).
    let id: Int
    let firstNumber: UInt32?
    let lastNumber: UInt32?
    let episodes: [Episode]
    var isSpecials: Bool { id == 0 }

    /// Dynamically localized chunk title so cached chunks update immediately on live language switches.
    var label: String {
        if isSpecials {
            return L10n.Media.specials
        }
        if let first = firstNumber, let last = lastNumber {
            if first == last {
                return L10n.Media.episodeNumber(episode: Int(first))
            }
            return PolarL10n.format("apple_detail.episodesRange", defaultValue: "Episodes %1$lld–%2$lld", Int64(first), Int64(last))
        }
        return L10n.Detail.episodes
    }
}

/// Detects continuous long-running anime (One Piece, Bleach, Naruto, Shippuden, HxH 2011, Black Clover,
/// DBZ/DBS, Fairy Tail, Detective Conan, Gintama, etc.) whose IMDb/Cinemeta catalog splits one continuous
/// run into arbitrary seasons, and groups regular episodes into 100-episode chunks (`Episodes 1–100`, …)
/// with continuous `1..N` numbering while preserving underlying `tt…:s:e` video IDs.
enum AnimeContinuousOrder {
    static func isContinuousLongAnime(
        episodes: [Episode],
        isAnime: Bool,
        animeSeasons: [AnimeSeasonMapping]
    ) -> Bool {
        guard isAnime else { return false }
        let regular = episodes.filter { $0.season > 0 }
        guard !regular.isEmpty else { return false }

        var countsBySeason: [UInt32: Int] = [:]
        for ep in regular {
            countsBySeason[ep.season, default: 0] += 1
        }
        let cmSeasonCount = countsBySeason.count
        let maxSeasonEps = countsBySeason.values.max() ?? 0

        let tvEntries = animeSeasons.filter { mapping in
            guard let t = mapping.title?.trimmingCharacters(in: .whitespacesAndNewlines), !t.isEmpty else {
                return true
            }
            let upper = t.uppercased()
            return upper == "TV" || upper == "ONA"
        }

        let tmdbSeasons = Set(tvEntries.compactMap { $0.tmdbSeason ?? $0.season }.filter { $0 > 0 })
        let tvdbSeasons = Set(tvEntries.compactMap { $0.tvdbSeason }.filter { $0 > 0 })
        let mappedSeasonCount = max(tmdbSeasons.count, tvdbSeasons.count)
        let mappedAll = tmdbSeasons.union(tvdbSeasons)

        if regular.count > 100 {
            if cmSeasonCount <= 1 { return true }
            if maxSeasonEps > 100 { return true }
            if tvEntries.count <= 1 { return true }
            if mappedSeasonCount <= 1 { return true }
            if mappedSeasonCount * 2 <= cmSeasonCount { return true }
            if !mappedAll.contains(1) && cmSeasonCount >= mappedSeasonCount + 3 { return true }
            return false
        }

        if regular.count >= 50 && cmSeasonCount >= 2 && tvEntries.count == 1 {
            return true
        }
        return false
    }

    /// Groups regular episodes (`season > 0`) sorted by `(season, episode)` into `chunkSize` chunks
    /// (`Episodes 1–100`, `Episodes 101–200`, …) plus `Specials` (`id == 0`) if present.
    static func chunkGroups(
        episodes: [Episode],
        chunkSize: Int = 100
    ) -> (groups: [EpisodeChunkGroup], absoluteNumbers: [String: UInt32], groupOf: [String: Int]) {
        let regular = episodes
            .filter { $0.season > 0 }
            .sorted { ($0.season, $0.episode) < ($1.season, $1.episode) }
        let specials = episodes
            .filter { $0.season == 0 }
            .sorted { $0.episode < $1.episode }

        var absMap: [String: UInt32] = [:]
        absMap.reserveCapacity(regular.count)
        var groupOf: [String: Int] = [:]
        groupOf.reserveCapacity(episodes.count)
        var groups: [EpisodeChunkGroup] = []

        let size = max(1, chunkSize)
        var start = 0
        var chunkIndex = 1
        while start < regular.count {
            let end = min(regular.count, start + size)
            let slice = Array(regular[start..<end])
            let firstNum = UInt32(start + 1)
            let lastNum = UInt32(end)
            for (offset, ep) in slice.enumerated() {
                absMap[ep.id] = UInt32(start + offset + 1)
                groupOf[ep.id] = chunkIndex
            }
            groups.append(
                EpisodeChunkGroup(
                    id: chunkIndex,
                    firstNumber: firstNum,
                    lastNumber: lastNum,
                    episodes: slice
                )
            )
            start = end
            chunkIndex += 1
        }

        if !specials.isEmpty {
            for ep in specials {
                groupOf[ep.id] = 0
            }
            groups.append(
                EpisodeChunkGroup(
                    id: 0,
                    firstNumber: nil,
                    lastNumber: nil,
                    episodes: specials
                )
            )
        }

        return (groups, absMap, groupOf)
    }

    static func primaryTvMalId(animeSeasons: [AnimeSeasonMapping], fallback: UInt32?) -> UInt32? {
        let tvEntries = animeSeasons.filter { mapping in
            guard let t = mapping.title?.trimmingCharacters(in: .whitespacesAndNewlines), !t.isEmpty else {
                return true
            }
            let upper = t.uppercased()
            return upper == "TV" || upper == "ONA"
        }
        return tvEntries.first(where: { $0.malId != nil })?.malId ?? fallback
    }
}

/// Adaptive WCAG-safe colours for anime filler & recap markers across Dark and Light Mode
/// (matching `--epg-mark` in `src/desk/title-family.css`).
private enum EpisodeFlagColors {
    static let filler = Color(UIColor { traits in
        traits.userInterfaceStyle == .light
            ? UIColor(red: 180.0 / 255.0, green: 83.0 / 255.0, blue: 9.0 / 255.0, alpha: 1)    // #B45309
            : UIColor(red: 245.0 / 255.0, green: 158.0 / 255.0, blue: 11.0 / 255.0, alpha: 1)  // #F59E0B
    })

    static let recap = Color(UIColor { traits in
        traits.userInterfaceStyle == .light
            ? UIColor(red: 3.0 / 255.0, green: 105.0 / 255.0, blue: 161.0 / 255.0, alpha: 1)   // #0369A1
            : UIColor(red: 56.0 / 255.0, green: 189.0 / 255.0, blue: 248.0 / 255.0, alpha: 1)  // #38BDF8
    })
}

/// Parses an episode runtime string (`"24m"`, `"45 min"`, `"1h 12m"`, `"50"`) into seconds.
private enum EpisodeRuntimeParser {
    private static let hoursRegex = try? NSRegularExpression(pattern: #"(\d+)\s*(?:hrs?|h)\b"#)
    private static let minutesRegex = try? NSRegularExpression(pattern: #"(\d+)\s*(?:mins?|m)\b"#)

    static func parseSeconds(_ raw: String?) -> Double? {
        guard let raw else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !trimmed.isEmpty else { return nil }
        if let plainMinutes = Double(trimmed), plainMinutes > 0 {
            return plainMinutes * 60
        }
        var totalMinutes: Double = 0
        var matched = false
        let ns = trimmed as NSString
        let range = NSRange(location: 0, length: ns.length)
        if let match = hoursRegex?.firstMatch(in: trimmed, range: range),
           match.numberOfRanges > 1,
           let hours = Double(ns.substring(with: match.range(at: 1))) {
            totalMinutes += hours * 60
            matched = true
        }
        if let match = minutesRegex?.firstMatch(in: trimmed, range: range),
           match.numberOfRanges > 1,
           let mins = Double(ns.substring(with: match.range(at: 1))) {
            totalMinutes += mins
            matched = true
        }
        return matched && totalMinutes > 0 ? totalMinutes * 60 : nil
    }
}

/// Per-episode filler/recap lookup that keeps seasons isolated in `.absolute` and custom TMDB order modes (`APPLE-30`).
enum EpisodeFlagLookup {
    static func flagSet(
        for episode: Episode,
        absoluteFlags: EpisodeFlagSet,
        flagsBySeason: [UInt32: EpisodeFlagSet],
        useAbsoluteFlags: Bool
    ) -> EpisodeFlagSet {
        if useAbsoluteFlags {
            return absoluteFlags
        }
        if let perSeason = flagsBySeason[episode.season] {
            return perSeason
        }
        return flagsBySeason.isEmpty ? absoluteFlags : EpisodeFlagSet()
    }

    static func isFiller(
        episode: Episode,
        flagNumber: UInt32,
        absoluteFlags: EpisodeFlagSet,
        flagsBySeason: [UInt32: EpisodeFlagSet],
        useAbsoluteFlags: Bool
    ) -> Bool {
        guard episode.season > 0 else { return false }
        return flagSet(
            for: episode,
            absoluteFlags: absoluteFlags,
            flagsBySeason: flagsBySeason,
            useAbsoluteFlags: useAbsoluteFlags
        ).filler.contains(flagNumber)
    }

    static func isRecap(
        episode: Episode,
        flagNumber: UInt32,
        absoluteFlags: EpisodeFlagSet,
        flagsBySeason: [UInt32: EpisodeFlagSet],
        useAbsoluteFlags: Bool
    ) -> Bool {
        guard episode.season > 0 else { return false }
        return flagSet(
            for: episode,
            absoluteFlags: absoluteFlags,
            flagsBySeason: flagsBySeason,
            useAbsoluteFlags: useAbsoluteFlags
        ).recap.contains(flagNumber)
    }
}

/// A season's episodes in the title sheet (`TitleBody.tsx` Episodes / `AnimeTitle.tsx` AnimeEpisodes): the
/// season chooser, episode order & filter tools, layout switch, search, and episodes with interactive actions.
struct TitleEpisodesSection: View {
    let card: Card
    let seasons: [UInt32]
    @Binding var selectedSeason: UInt32
    let episodes: [Episode]
    let progress: [String: Resume]
    let flags: EpisodeFlagSet
    /// Per-season filler/recap flags for non-continuous multi-season views (`.absolute` & custom TMDB orders).
    var flagsBySeason: [UInt32: EpisodeFlagSet] = [:]
    /// Ensures per-season flags are fetched when multi-season order views display additional seasons.
    var onEnsureSeasonFlags: (([UInt32]) -> Void)? = nil
    /// IMDb's rating per `season:episode`.
    let ratings: [String: Double]
    let runtime: String?
    var runtimeSeconds: Double? = nil
    let upNextId: String?
    let isAnime: Bool
    /// Every episode of the show, for search and absolute numbering.
    var allEpisodes: [Episode] = []
    /// Opens Episode Ratings, when the show has enough rated to chart.
    var onShowRatings: (() -> Void)? = nil
    @Bindable var model: AppModel
    let onPlay: (Episode) -> Void
    /// Always opens the Sources overlay (ignoring Auto-Pick).
    var onChooseSource: ((Episode) -> Void)? = nil
    /// Starts or chooses a download for an episode.
    var onDownload: ((Episode) -> Void)? = nil
    /// Marks a single episode watched (`true`) or unwatched (`false`).
    var onToggleWatched: ((Episode, Bool) -> Void)? = nil
    /// Marks all released episodes in the visible season watched.
    var onMarkSeasonWatched: (([Episode]) -> Void)? = nil
    /// Marks all episodes in the visible season unwatched.
    var onMarkSeasonUnwatched: (([Episode]) -> Void)? = nil
    /// Alternate TMDB episode orders (DVD, Absolute, Story Arcs…) when available.
    var episodeOrderOptions: [EpisodeOrderOption] = []
    /// Active fetched TMDB episode order (nil when using Aired or built-in Continuous Absolute).
    var activeOrderResult: EpisodeOrderResult? = nil
    /// Selects a TMDB episode order by group ID, or `nil` to return to Aired order.
    var onSelectEpisodeOrder: ((String?) -> Void)? = nil
    /// When `true`, defaults to continuous 100-episode chunks (`Episodes 1–100`, …) instead of IMDb seasons.
    var isContinuousAnime: Bool = false
    /// When `true`, indexes filler/recap flags by continuous absolute episode number instead of per-season number.
    var useAbsoluteFlags: Bool = false
    /// Synced active chunk ID (`1..K`, `0` = Specials) for continuous long-running anime.
    var selectedChunkId: Binding<Int>? = nil
    /// Optional precomputed continuous chunk layout from `TitleDetailView` to avoid re-sorting on initial render.
    var precomputedChunks: (groups: [EpisodeChunkGroup], absoluteNumbers: [String: UInt32], groupOf: [String: Int])? = nil

    @State private var searching = false
    @State private var query = ""
    @FocusState private var searchFocused: Bool
    @AppStorage("polarity.prefs.animeHideRecaps") private var hideRecapsPref = false
    @AppStorage("polarity.prefs.animeSkipFiller") private var skipFillerPref = false
    @State private var hideRecaps = false
    @State private var hideFiller = false
    @State private var initializedAnimeFilterPrefs = false
    @State private var hideWatched = false
    @State private var reversed = false
    @State private var order: EpisodeOrderChoice = .aired
    @State private var forceAiredSeasons = false
    @State private var internalChunkId: Int?
    @State private var selectedOrderGroupIdx: Int = 0
    @State private var page: Int?
    /// The side the season (or range) just chosen comes in from.
    @State private var swapEdge: Edge = .trailing
    @State private var confirmingSeasonAction: SeasonWatchedAction?
    @State private var cachedChunkLayout: ChunkLayoutCache?
    @State private var cachedPoolStates: PoolStatesCache?
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarSpoilers) private var spoilers
    @Environment(\.polarToast) private var polarToast
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass

    private var isRegularLayout: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private enum SeasonWatchedAction {
        case markWatched
        case markUnwatched
    }

    private struct EpisodesFingerprint: Equatable {
        let count: Int
        let firstId: String?
        let midId: String?
        let lastId: String?

        init(_ episodes: [Episode]) {
            count = episodes.count
            firstId = episodes.first?.id
            midId = episodes.isEmpty ? nil : episodes[episodes.count / 2].id
            lastId = episodes.last?.id
        }
    }

    private struct ChunkLayoutKey: Equatable {
        let fingerprint: EpisodesFingerprint
        let populated: Bool
    }

    private struct ChunkLayoutCache {
        let key: ChunkLayoutKey
        let groups: [EpisodeChunkGroup]
        let absoluteNumbers: [String: UInt32]
        let groupOf: [String: Int]
        let regularCount: Int
    }

    private struct PoolCacheKey: Equatable {
        let selectedSeason: UInt32
        let activeChunkId: Int?
        let order: EpisodeOrderChoice
        let forceAiredSeasons: Bool
        let activeOrderId: String?
        let selectedOrderGroupIdx: Int
        let isContinuousAnime: Bool
        let episodesFingerprint: EpisodesFingerprint
        let allEpisodesFingerprint: EpisodesFingerprint
        let progress: [String: Resume]
        let watchedThreshold: Int
        let useAbsoluteFlags: Bool
        let flags: EpisodeFlagSet
        let flagsBySeason: [UInt32: EpisodeFlagSet]
    }

    private struct PoolStatesCache {
        let key: PoolCacheKey
        let basePool: [Episode]
        let statesById: [String: EpisodeState]
        let poolIndexById: [String: Int]
        let allReleasedInSeason: [Episode]
        let unwatchedReleased: [Episode]
        let progressEpisodes: [Episode]
        let watchedInPool: Int
        let regularWatchedCount: Int
        let hasFiller: Bool
        let hasRecap: Bool
        let visibleRegularSeasons: [UInt32]
    }

    /// Episodes a range shows at a time; a long season (One Piece) picks its range.
    private static let pageSize = 100

    private var showRatings: Bool { model.settings.ratingsEnabled }

    private func allowGrid(poolCount: Int) -> Bool {
        isAnime || poolCount > 40
    }

    private func resolvedLayout(poolCount: Int) -> EpisodeLayoutChoice {
        // Settings → Browsing → Episode Layout, which the switch here also sets.
        let chosen = EpisodeLayoutChoice(rawValue: model.settings.episodeLayout) ?? .row
        return chosen == .grid && !allowGrid(poolCount: poolCount) ? .row : chosen
    }

    private var allSourceEpisodes: [Episode] {
        allEpisodes.isEmpty ? episodes : allEpisodes
    }

    private var isContinuousChunkMode: Bool {
        isContinuousAnime && activeOrderResult == nil && !forceAiredSeasons
    }

    private var isContinuousNumbering: Bool {
        isContinuousChunkMode || (activeOrderResult == nil && order == .absolute)
    }

    private var isSearchActive: Bool {
        searching && !query.trimmingCharacters(in: .whitespaces).isEmpty
    }

    private var needsChunkLayout: Bool {
        isContinuousChunkMode || isContinuousNumbering || useAbsoluteFlags || isSearchActive
    }

    private func currentChunkKey(source: [Episode]) -> ChunkLayoutKey {
        ChunkLayoutKey(
            fingerprint: EpisodesFingerprint(source),
            populated: needsChunkLayout
        )
    }

    private func computeChunkLayout() -> ChunkLayoutCache {
        let source = allSourceEpisodes
        let key = currentChunkKey(source: source)
        guard key.populated, !source.isEmpty else {
            return ChunkLayoutCache(
                key: key,
                groups: [],
                absoluteNumbers: [:],
                groupOf: [:],
                regularCount: 0
            )
        }
        if let pre = precomputedChunks,
           !pre.groups.isEmpty,
           pre.groupOf.count == source.count,
           source.first.map({ pre.groupOf[$0.id] != nil }) ?? true,
           source.last.map({ pre.groupOf[$0.id] != nil }) ?? true {
            return ChunkLayoutCache(
                key: key,
                groups: pre.groups,
                absoluteNumbers: pre.absoluteNumbers,
                groupOf: pre.groupOf,
                regularCount: pre.absoluteNumbers.count
            )
        }
        let raw = AnimeContinuousOrder.chunkGroups(episodes: source, chunkSize: Self.pageSize)
        return ChunkLayoutCache(
            key: key,
            groups: raw.groups,
            absoluteNumbers: raw.absoluteNumbers,
            groupOf: raw.groupOf,
            regularCount: raw.absoluteNumbers.count
        )
    }

    private func resolveChunkLayout() -> ChunkLayoutCache {
        let key = currentChunkKey(source: allSourceEpisodes)
        if let cached = cachedChunkLayout, cached.key == key {
            return cached
        }
        return computeChunkLayout()
    }

    private func resolveActiveChunk(in layout: ChunkLayoutCache) -> EpisodeChunkGroup? {
        guard !layout.groups.isEmpty else { return nil }
        if let bound = selectedChunkId?.wrappedValue, let match = layout.groups.first(where: { $0.id == bound }) {
            return match
        }
        if let local = internalChunkId, let match = layout.groups.first(where: { $0.id == local }) {
            return match
        }
        if let upNextId, let groupId = layout.groupOf[upNextId], let match = layout.groups.first(where: { $0.id == groupId }) {
            return match
        }
        return layout.groups.first
    }

    @inline(__always)
    private func flagNumber(for ep: Episode, absNums: [String: UInt32]) -> UInt32 {
        useAbsoluteFlags ? (absNums[ep.id] ?? ep.episode) : ep.episode
    }

    @inline(__always)
    private func displayNumber(for ep: Episode, absNums: [String: UInt32]) -> UInt32 {
        isContinuousNumbering ? (absNums[ep.id] ?? ep.episode) : ep.episode
    }

    private func currentPoolKey(for layout: ChunkLayoutCache) -> PoolCacheKey {
        PoolCacheKey(
            selectedSeason: selectedSeason,
            activeChunkId: isContinuousChunkMode ? resolveActiveChunk(in: layout)?.id : nil,
            order: order,
            forceAiredSeasons: forceAiredSeasons,
            activeOrderId: activeOrderResult?.id,
            selectedOrderGroupIdx: selectedOrderGroupIdx,
            isContinuousAnime: isContinuousAnime,
            episodesFingerprint: EpisodesFingerprint(episodes),
            allEpisodesFingerprint: layout.key.fingerprint,
            progress: progress,
            watchedThreshold: model.settings.watchedThreshold,
            useAbsoluteFlags: useAbsoluteFlags,
            flags: flags,
            flagsBySeason: flagsBySeason
        )
    }

    private func computePoolStates(using layout: ChunkLayoutCache, key: PoolCacheKey) -> PoolStatesCache {
        let pool: [Episode]
        if let activeOrderResult, !activeOrderResult.groups.isEmpty {
            let safeIdx = min(max(0, selectedOrderGroupIdx), activeOrderResult.groups.count - 1)
            let byId = Dictionary(allSourceEpisodes.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            let mapped = activeOrderResult.groups[safeIdx].episodes.compactMap { byId[$0] }
            pool = mapped.isEmpty ? episodes : mapped
        } else if isContinuousChunkMode {
            pool = resolveActiveChunk(in: layout)?.episodes ?? episodes
        } else if order == .absolute {
            let regular: [Episode]
            if layout.key.populated && !layout.groups.isEmpty {
                var flat: [Episode] = []
                flat.reserveCapacity(layout.regularCount)
                for group in layout.groups where !group.isSpecials {
                    flat.append(contentsOf: group.episodes)
                }
                regular = flat
            } else {
                regular = allSourceEpisodes
                    .filter { $0.season > 0 }
                    .sorted { ($0.season, $0.episode) < ($1.season, $1.episode) }
            }
            pool = regular.isEmpty ? episodes : regular
        } else {
            if !episodes.isEmpty {
                pool = episodes
            } else if !allEpisodes.isEmpty {
                pool = allEpisodes
                    .filter { $0.season == selectedSeason }
                    .sorted { $0.episode < $1.episode }
            } else {
                pool = []
            }
        }

        let absNums = layout.absoluteNumbers
        let now = Date()
        var states: [String: EpisodeState] = [:]
        states.reserveCapacity(pool.count)
        var poolIndexById: [String: Int] = [:]
        poolIndexById.reserveCapacity(pool.count)
        var released: [Episode] = []
        released.reserveCapacity(pool.count)
        var unwatchedReleased: [Episode] = []
        unwatchedReleased.reserveCapacity(pool.count)
        var progressEpisodes: [Episode] = []
        var watchedCount = 0
        var hasFiller = false
        var hasRecap = false
        var seenSeasons = Set<UInt32>()
        var visibleRegularSeasons: [UInt32] = []

        for (index, ep) in pool.enumerated() {
            if poolIndexById[ep.id] == nil {
                poolIndexById[ep.id] = index
            }
            let resume = progress[ep.id]
            let state = EpisodeState(ep, progress: resume, now: now)
            if states[ep.id] == nil {
                states[ep.id] = state
            }
            if !state.unreleased {
                released.append(ep)
                if !state.watched {
                    unwatchedReleased.append(ep)
                }
            }
            if state.watched {
                watchedCount += 1
            }
            if (resume?.position ?? 0) > 0 || state.watched {
                progressEpisodes.append(ep)
            }
            if ep.season > 0 {
                if seenSeasons.insert(ep.season).inserted {
                    visibleRegularSeasons.append(ep.season)
                }
                if !hasFiller || !hasRecap {
                    let flagNum = useAbsoluteFlags ? (absNums[ep.id] ?? ep.episode) : ep.episode
                    let flagSet = EpisodeFlagLookup.flagSet(
                        for: ep,
                        absoluteFlags: flags,
                        flagsBySeason: flagsBySeason,
                        useAbsoluteFlags: useAbsoluteFlags
                    )
                    if !hasFiller && flagSet.filler.contains(flagNum) {
                        hasFiller = true
                    }
                    if !hasRecap && flagSet.recap.contains(flagNum) {
                        hasRecap = true
                    }
                }
            }
        }

        let threshold = PolarWatched.threshold
        var regularWatched = 0
        if isContinuousChunkMode {
            for ep in allSourceEpisodes where ep.season > 0 {
                if let p = progress[ep.id], p.duration > 0, (p.position / p.duration) >= threshold {
                    regularWatched += 1
                }
            }
        }

        return PoolStatesCache(
            key: key,
            basePool: pool,
            statesById: states,
            poolIndexById: poolIndexById,
            allReleasedInSeason: released,
            unwatchedReleased: unwatchedReleased,
            progressEpisodes: progressEpisodes,
            watchedInPool: watchedCount,
            regularWatchedCount: regularWatched,
            hasFiller: hasFiller,
            hasRecap: hasRecap,
            visibleRegularSeasons: visibleRegularSeasons
        )
    }

    private func resolvePoolStates(using layout: ChunkLayoutCache) -> PoolStatesCache {
        let key = currentPoolKey(for: layout)
        if let cached = cachedPoolStates, cached.key == key {
            return cached
        }
        return computePoolStates(using: layout, key: key)
    }

    private func rebuildAllCaches() {
        let layout = computeChunkLayout()
        cachedChunkLayout = layout
        cachedPoolStates = computePoolStates(using: layout, key: currentPoolKey(for: layout))
    }

    private func rebuildPoolCaches() {
        let layout = resolveChunkLayout()
        if cachedChunkLayout?.key != layout.key {
            cachedChunkLayout = layout
        }
        cachedPoolStates = computePoolStates(using: layout, key: currentPoolKey(for: layout))
    }

    private func computeShelf(using layout: ChunkLayoutCache, pool: PoolStatesCache) -> [Episode] {
        var list = pool.basePool
        let absNums = layout.absoluteNumbers
        if hideRecaps {
            list = list.filter { ep in
                !EpisodeFlagLookup.isRecap(
                    episode: ep,
                    flagNumber: flagNumber(for: ep, absNums: absNums),
                    absoluteFlags: flags,
                    flagsBySeason: flagsBySeason,
                    useAbsoluteFlags: useAbsoluteFlags
                )
            }
        }
        if hideFiller {
            list = list.filter { ep in
                !EpisodeFlagLookup.isFiller(
                    episode: ep,
                    flagNumber: flagNumber(for: ep, absNums: absNums),
                    absoluteFlags: flags,
                    flagsBySeason: flagsBySeason,
                    useAbsoluteFlags: useAbsoluteFlags
                )
            }
        }
        if hideWatched {
            let states = pool.statesById
            list = list.filter { states[$0.id]?.watched != true }
        }
        if reversed {
            list.reverse()
        }
        return list
    }

    private func computeCurrentPage(in shelfList: [Episode], pages: Int) -> Int {
        if let page { return min(page, pages - 1) }
        let at = shelfList.firstIndex { $0.id == upNextId } ?? 0
        return min(pages - 1, at / Self.pageSize)
    }

    private static let searchSeasonEpisodeRegex = try! NSRegularExpression(
        pattern: #"^(?:s(\d+)[\s:.\-]*e(\d+)|(\d+)\s*x\s*(\d+))$"#,
        options: .caseInsensitive
    )

    private static let searchEpisodeNumRegex = try! NSRegularExpression(
        pattern: #"^(?:ep(?:isode)?\.?|e|#)\s*(\d+)$"#,
        options: .caseInsensitive
    )

    /// Episodes the search finds across the show: by number, S×E code, absolute number, name, or story.
    private func computeFound(using layout: ChunkLayoutCache, pool statesCache: PoolStatesCache) -> [Episode] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return [] }

        let ns = q as NSString
        let fullRange = NSRange(location: 0, length: ns.length)

        var parsedSeasonEpisode: (season: UInt32, episode: UInt32)?
        if let match = Self.searchSeasonEpisodeRegex.firstMatch(in: q, range: fullRange) {
            if match.range(at: 1).location != NSNotFound,
               match.range(at: 2).location != NSNotFound,
               let s = UInt32(ns.substring(with: match.range(at: 1))),
               let e = UInt32(ns.substring(with: match.range(at: 2))) {
                parsedSeasonEpisode = (s, e)
            } else if match.range(at: 3).location != NSNotFound,
                      match.range(at: 4).location != NSNotFound,
                      let s = UInt32(ns.substring(with: match.range(at: 3))),
                      let e = UInt32(ns.substring(with: match.range(at: 4))) {
                parsedSeasonEpisode = (s, e)
            }
        }

        var parsedEpisodeNumber: UInt32? = UInt32(q)
        if parsedEpisodeNumber == nil,
           let match = Self.searchEpisodeNumRegex.firstMatch(in: q, range: fullRange),
           match.range(at: 1).location != NSNotFound {
            parsedEpisodeNumber = UInt32(ns.substring(with: match.range(at: 1)))
        }

        let pool = allSourceEpisodes
        let absMap = layout.absoluteNumbers
        let hideUnwatchedOverviews = spoilers.hideOverviews
        let states = statesCache.statesById
        let now = Date()

        return pool.filter { ep in
            if let se = parsedSeasonEpisode, ep.season == se.season && ep.episode == se.episode {
                return true
            }
            if let num = parsedEpisodeNumber, ep.episode == num || absMap[ep.id] == num {
                return true
            }
            if ep.title.lowercased().contains(q) {
                return true
            }
            if let overview = ep.overview, !overview.isEmpty {
                if hideUnwatchedOverviews {
                    let state = states[ep.id] ?? EpisodeState(ep, progress: progress[ep.id], now: now)
                    guard state.watched else { return false }
                }
                if overview.lowercased().contains(q) {
                    return true
                }
            }
            return false
        }
    }

    private func rangeLabel(_ i: Int, in shelfList: [Episode], absNums: [String: UInt32]) -> String {
        let start = i * Self.pageSize
        let end = min(shelfList.count, start + Self.pageSize) - 1
        guard start < shelfList.count, end >= start else { return "" }
        let firstNum = displayNumber(for: shelfList[start], absNums: absNums)
        let lastNum = displayNumber(for: shelfList[end], absNums: absNums)
        if firstNum == lastNum {
            return L10n.Media.episodeNumber(episode: Int(firstNum))
        }
        return PolarL10n.format("apple_detail.episodesRange", defaultValue: "Episodes %1$lld–%2$lld", Int64(firstNum), Int64(lastNum))
    }

    private var totalEpisodeCount: Int {
        allEpisodes.isEmpty ? episodes.count : allEpisodes.count
    }

    private func hasActiveEpisodeControls(pool: PoolStatesCache) -> Bool {
        activeOrderResult != nil
            || forceAiredSeasons
            || (!isContinuousAnime && order == .absolute)
            || reversed
            || hideWatched
            || (hideFiller && pool.hasFiller)
            || (hideRecaps && pool.hasRecap)
            || model.settings.hideEpisodeThumbs
            || model.settings.hideEpisodeDescriptions
    }

    /// Unwatched released episodes in the visible pool respecting active filler/recap filters.
    private func seasonMarkWatchedTargets(pool: PoolStatesCache, absNums: [String: UInt32]) -> [Episode] {
        let skipFiller = hideFiller && pool.hasFiller
        let skipRecap = hideRecaps && pool.hasRecap
        guard skipFiller || skipRecap else { return pool.unwatchedReleased }
        return pool.unwatchedReleased.filter { ep in
            let flagNum = flagNumber(for: ep, absNums: absNums)
            if skipFiller && EpisodeFlagLookup.isFiller(
                episode: ep,
                flagNumber: flagNum,
                absoluteFlags: flags,
                flagsBySeason: flagsBySeason,
                useAbsoluteFlags: useAbsoluteFlags
            ) {
                return false
            }
            if skipRecap && EpisodeFlagLookup.isRecap(
                episode: ep,
                flagNumber: flagNum,
                absoluteFlags: flags,
                flagsBySeason: flagsBySeason,
                useAbsoluteFlags: useAbsoluteFlags
            ) {
                return false
            }
            return true
        }
    }

    private func isEpisodeEligibleForMarkUpTo(
        _ candidate: Episode,
        state: EpisodeState,
        absNums: [String: UInt32]
    ) -> Bool {
        if state.unreleased || state.watched { return false }
        let flagNum = flagNumber(for: candidate, absNums: absNums)
        if hideFiller && EpisodeFlagLookup.isFiller(
            episode: candidate,
            flagNumber: flagNum,
            absoluteFlags: flags,
            flagsBySeason: flagsBySeason,
            useAbsoluteFlags: useAbsoluteFlags
        ) {
            return false
        }
        if hideRecaps && EpisodeFlagLookup.isRecap(
            episode: candidate,
            flagNumber: flagNum,
            absoluteFlags: flags,
            flagsBySeason: flagsBySeason,
            useAbsoluteFlags: useAbsoluteFlags
        ) {
            return false
        }
        return true
    }

    /// Builds an O(1)-per-row lookup for the `"Mark up to Ep N as Watched"` context menu item
    /// so row creation never scans or sorts all episodes; the target slice is computed lazily on tap.
    private func buildMarkUpToLookup(
        chunkCache: ChunkLayoutCache,
        pool: PoolStatesCache,
        searchActive: Bool
    ) -> (Episode) -> (label: String, perform: () -> Void)? {
        let absNums = chunkCache.absoluteNumbers
        let states = pool.statesById
        let poolIndexById = pool.poolIndexById
        let now = Date()
        let continuousNumbering = isContinuousNumbering

        var firstEligiblePoolIdx: Int?
        for (idx, candidate) in pool.basePool.enumerated() {
            let state = states[candidate.id] ?? EpisodeState(candidate, progress: progress[candidate.id], now: now)
            if isEpisodeEligibleForMarkUpTo(candidate, state: state, absNums: absNums) {
                firstEligiblePoolIdx = idx
                break
            }
        }

        // In continuous numbering, regular episodes always use one unified 1..N scope
        // across both Chunk view and Search so "Mark up to Ep N" behaves consistently.
        var firstEligibleRegularNum: UInt32?
        if continuousNumbering {
            outer: for group in chunkCache.groups where !group.isSpecials {
                for candidate in group.episodes {
                    let state = states[candidate.id] ?? EpisodeState(candidate, progress: progress[candidate.id], now: now)
                    if isEpisodeEligibleForMarkUpTo(candidate, state: state, absNums: absNums) {
                        firstEligibleRegularNum = absNums[candidate.id]
                        break outer
                    }
                }
            }
        }

        var firstEligibleEpBySeason: [UInt32: UInt32] = [:]
        if searchActive {
            for candidate in allSourceEpisodes {
                if continuousNumbering && candidate.season > 0 { continue }
                if let existing = firstEligibleEpBySeason[candidate.season], candidate.episode >= existing {
                    continue
                }
                let state = states[candidate.id] ?? EpisodeState(candidate, progress: progress[candidate.id], now: now)
                if isEpisodeEligibleForMarkUpTo(candidate, state: state, absNums: absNums) {
                    firstEligibleEpBySeason[candidate.season] = candidate.episode
                }
            }
        }

        return { target in
            let eligible: Bool
            if continuousNumbering && target.season > 0 {
                if let firstNum = firstEligibleRegularNum, let targetNum = absNums[target.id] {
                    eligible = targetNum > firstNum
                } else {
                    eligible = false
                }
            } else if let targetIdx = poolIndexById[target.id] {
                eligible = firstEligiblePoolIdx.map { targetIdx > $0 } ?? false
            } else if let firstEp = firstEligibleEpBySeason[target.season] {
                eligible = target.episode > firstEp
            } else {
                eligible = false
            }

            guard eligible else { return nil }
            let num = displayNumber(for: target, absNums: absNums)
            return (
                label: PolarL10n.format("apple_detail.markUpToEpisodeWatched", defaultValue: "Mark up to Ep %1$lld as Watched", Int64(num)),
                perform: {
                    performMarkUpTo(target: target, chunkCache: chunkCache, pool: pool)
                }
            )
        }
    }

    /// Computes chronological unwatched released episodes up to `target` lazily when the user taps the action.
    private func performMarkUpTo(target: Episode, chunkCache: ChunkLayoutCache, pool: PoolStatesCache) {
        let chronological: [Episode]
        let targetIdx: Int
        if isContinuousNumbering && target.season > 0 {
            var flat: [Episode] = []
            if chunkCache.key.populated && !chunkCache.groups.isEmpty {
                flat.reserveCapacity(chunkCache.regularCount)
                for group in chunkCache.groups where !group.isSpecials {
                    flat.append(contentsOf: group.episodes)
                }
            } else {
                flat = allSourceEpisodes
                    .filter { $0.season > 0 }
                    .sorted { ($0.season, $0.episode) < ($1.season, $1.episode) }
            }
            guard let idx = flat.firstIndex(where: { $0.id == target.id }) else { return }
            chronological = flat
            targetIdx = idx
        } else if let idx = pool.poolIndexById[target.id], idx < pool.basePool.count {
            chronological = pool.basePool
            targetIdx = idx
        } else {
            let seasonEps = allSourceEpisodes
                .filter { $0.season == target.season }
                .sorted { $0.episode < $1.episode }
            guard let idx = seasonEps.firstIndex(where: { $0.id == target.id }) else { return }
            chronological = seasonEps
            targetIdx = idx
        }

        let absNums = chunkCache.absoluteNumbers
        let states = pool.statesById
        let now = Date()
        var toMark: [Episode] = []
        var hasEarlierUnwatched = false
        for i in 0...targetIdx {
            let candidate = chronological[i]
            let state = states[candidate.id] ?? EpisodeState(candidate, progress: progress[candidate.id], now: now)
            guard isEpisodeEligibleForMarkUpTo(candidate, state: state, absNums: absNums) else { continue }
            toMark.append(candidate)
            if i < targetIdx {
                hasEarlierUnwatched = true
            }
        }

        guard hasEarlierUnwatched, !toMark.isEmpty else { return }
        triggerSeasonMarkWatched(toMark)
    }

    private func performBatchMarkWatched(_ targets: [Episode]) {
        guard !targets.isEmpty else { return }
        let snapshots = model.markEpisodesWatched(
            episodes: targets,
            card: card,
            runtimeSec: runtimeSeconds ?? EpisodeRuntimeParser.parseSeconds(runtime)
        )
        let count = targets.count
        let message = PolarL10n.format(
            "apple_detail.markedEpisodesWatched",
            defaultValue: "Marked %1$lld episodes as watched",
            Int64(count)
        )
        polarToast?.showUndo(
            message,
            tone: .success,
            icon: "checkmark.circle.fill",
            actionTitle: PolarL10n.string("apple_detail.undo", defaultValue: "Undo"),
            duration: 7.0
        ) {
            model.restoreResumes(snapshots)
        }
    }

    private func performBatchMarkUnwatched(_ targets: [Episode]) {
        guard !targets.isEmpty else { return }
        let snapshots = model.markEpisodesUnwatched(targets.map(\.id))
        let count = targets.count
        let message = PolarL10n.format(
            "apple_detail.markedEpisodesUnwatched",
            defaultValue: "Marked %1$lld episodes as unwatched",
            Int64(count)
        )
        polarToast?.showUndo(
            message,
            tone: .info,
            icon: "arrow.uturn.backward.circle.fill",
            actionTitle: PolarL10n.string("apple_detail.undo", defaultValue: "Undo"),
            duration: 7.0
        ) {
            model.restoreResumes(snapshots)
        }
    }

    private func triggerSeasonMarkWatched(_ targets: [Episode]) {
        guard !targets.isEmpty else { return }
        if let onMarkSeasonWatched {
            onMarkSeasonWatched(targets)
        } else {
            performBatchMarkWatched(targets)
        }
    }

    private func triggerSeasonMarkUnwatched(_ targets: [Episode]) {
        guard !targets.isEmpty else { return }
        if let onMarkSeasonUnwatched {
            onMarkSeasonUnwatched(targets)
        } else {
            performBatchMarkUnwatched(targets)
        }
    }

    var body: some View {
        let chunkCache = resolveChunkLayout()
        let pool = resolvePoolStates(using: chunkCache)
        let activeChunk = isContinuousChunkMode ? resolveActiveChunk(in: chunkCache) : nil
        let shelfList = computeShelf(using: chunkCache, pool: pool)
        let pageCount = max(1, Int(ceil(Double(shelfList.count) / Double(Self.pageSize))))
        let activePage = computeCurrentPage(in: shelfList, pages: pageCount)
        let searchActive = isSearchActive
        let visibleEpisodes: [Episode] = {
            if searchActive {
                return computeFound(using: chunkCache, pool: pool)
            }
            guard pageCount > 1 else { return shelfList }
            let start = activePage * Self.pageSize
            return Array(shelfList[start..<min(shelfList.count, start + Self.pageSize)])
        }()
        let currentLayout = resolvedLayout(poolCount: pool.basePool.count)
        let currentSeasonLabel = resolveSeasonLabel(activeChunk: activeChunk)
        let currentPoolKey = pool.key
        let markUpTo = buildMarkUpToLookup(chunkCache: chunkCache, pool: pool, searchActive: searchActive)
        let hasActiveVisibilityFilters = hideWatched || (hideFiller && pool.hasFiller) || (hideRecaps && pool.hasRecap)
        let neededFlagSeasons: [UInt32] = {
            guard isAnime, !useAbsoluteFlags else { return [] }
            if searchActive {
                var seen = Set<UInt32>()
                var out: [UInt32] = []
                for ep in visibleEpisodes where ep.season > 0 {
                    if seen.insert(ep.season).inserted {
                        out.append(ep.season)
                    }
                }
                return out
            }
            return pool.visibleRegularSeasons
        }()

        let stack = episodesStack(
            chunkCache: chunkCache,
            pool: pool,
            activeChunk: activeChunk,
            shelfList: shelfList,
            pageCount: pageCount,
            activePage: activePage,
            searchActive: searchActive,
            visibleEpisodes: visibleEpisodes,
            currentLayout: currentLayout,
            currentSeasonLabel: currentSeasonLabel,
            markUpTo: markUpTo,
            hasActiveVisibilityFilters: hasActiveVisibilityFilters
        )
        let prefetched = stack
            .task(id: "\(selectedSeason):\(activeChunk?.id ?? 0):\(selectedOrderGroupIdx):\(activePage):\(currentLayout.rawValue):\(visibleEpisodes.first?.id ?? ""):\(visibleEpisodes.count)") {
                guard currentLayout != .grid, !visibleEpisodes.isEmpty else { return }
                let startIdx: Int
                if currentLayout == .row, let upNextId, let idx = visibleEpisodes.firstIndex(where: { $0.id == upNextId }) {
                    startIdx = max(0, idx - 2)
                } else {
                    startIdx = 0
                }
                let endIdx = min(visibleEpisodes.count, startIdx + 12)
                let urls = visibleEpisodes[startIdx..<endIdx].compactMap { $0.thumbnail ?? card.background }
                guard !urls.isEmpty else { return }
                let prefetchSize: Int = switch currentLayout {
                case .row: 640
                case .list: isRegularLayout ? 480 : 320
                case .grid: 320
                }
                await ImagePipeline.shared.prefetch(urls: urls, maxPixelSize: prefetchSize)
            }
            .task(id: "\(isAnime)|\(useAbsoluteFlags)|\(neededFlagSeasons.map(String.init).joined(separator: ","))") {
                guard isAnime, !useAbsoluteFlags, !neededFlagSeasons.isEmpty else { return }
                onEnsureSeasonFlags?(neededFlagSeasons)
            }
        cacheObservers(prefetched, currentPoolKey: currentPoolKey)
            .confirmationDialog(
                confirmingSeasonAction == .markWatched
                    ? PolarL10n.format("apple_detail.markSeasonWatchedConfirmTitle", defaultValue: "Mark %1$@ as Watched?", currentSeasonLabel)
                    : PolarL10n.format("apple_detail.markSeasonUnwatchedConfirmTitle", defaultValue: "Mark %1$@ as Unwatched?", currentSeasonLabel),
                isPresented: Binding(
                    get: { confirmingSeasonAction != nil },
                    set: { if !$0 { confirmingSeasonAction = nil } }
                ),
                titleVisibility: .visible
            ) {
                seasonConfirmActions(pool: pool, chunkCache: chunkCache)
            }
    }

    @ViewBuilder
    private func episodesStack(
        chunkCache: ChunkLayoutCache,
        pool: PoolStatesCache,
        activeChunk: EpisodeChunkGroup?,
        shelfList: [Episode],
        pageCount: Int,
        activePage: Int,
        searchActive: Bool,
        visibleEpisodes: [Episode],
        currentLayout: EpisodeLayoutChoice,
        currentSeasonLabel: String,
        markUpTo: @escaping (Episode) -> (label: String, perform: () -> Void)?,
        hasActiveVisibilityFilters: Bool
    ) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            headerRow(
                chunkCache: chunkCache,
                pool: pool,
                activeChunk: activeChunk,
                currentLayout: currentLayout,
                seasonLabel: currentSeasonLabel
            )
            .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick, value: searching)

            if pageCount > 1 && !searchActive && !isContinuousChunkMode {
                episodeRangePicker(
                    shelfList: shelfList,
                    pageCount: pageCount,
                    activePage: activePage,
                    absNums: chunkCache.absoluteNumbers
                )
            }

            if searchActive && visibleEpisodes.isEmpty {
                VStack(spacing: 8) {
                    Text(PolarL10n.format("apple_detail.noEpisodesMatchQuery", defaultValue: "No episodes match “%1$@”.", query))
                        .polarText(.meta)
                        .foregroundStyle(PolarColors.inkTertiary)
                    Button(PolarL10n.string("apple_detail.clearSearch", defaultValue: "Clear Search")) {
                        PolarHaptics.selection()
                        query = ""
                    }
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.ink)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 20)
            } else if visibleEpisodes.isEmpty {
                VStack(spacing: 8) {
                    Text(
                        hasActiveVisibilityFilters
                            ? PolarL10n.string("apple_detail.noEpisodesMatchFilters", defaultValue: "No episodes match these filters.")
                            : PolarL10n.string("apple_detail.noEpisodesYet", defaultValue: "No episodes to play yet.")
                    )
                        .polarText(.meta)
                        .foregroundStyle(PolarColors.inkTertiary)
                    if hasActiveVisibilityFilters {
                        Button(PolarL10n.string("apple_detail.resetEpisodeFilters", defaultValue: "Reset Episode Filters")) {
                            PolarHaptics.selection()
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) {
                                hideWatched = false
                                hideFiller = false
                                hideRecaps = false
                            }
                        }
                        .polarText(.caption)
                        .foregroundStyle(PolarColors.ink)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 20)
            } else {
                ZStack(alignment: .topLeading) {
                    episodesBody(
                        chunkCache: chunkCache,
                        pool: pool,
                        activeChunk: activeChunk,
                        visibleEpisodes: visibleEpisodes,
                        currentLayout: currentLayout,
                        activePage: activePage,
                        searchActive: searchActive,
                        markUpTo: markUpTo
                    )
                    .id("\(selectedSeason):\(activeChunk?.id ?? 0):\(selectedOrderGroupIdx):\(forceAiredSeasons):\(order.rawValue):\(activePage):\(currentLayout.rawValue):\(searchActive)")
                    .transition(.polarSwap(from: swapEdge, reduced: reduceMotion))
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                }
            }
        }
    }

    /// Cache rebuilds and preference sync, split out of `body` so the type-checker sees smaller expressions.
    private func cacheObservers<Content: View>(_ content: Content, currentPoolKey: PoolCacheKey) -> some View {
        content
            .onAppear {
                if !initializedAnimeFilterPrefs {
                    initializedAnimeFilterPrefs = true
                    if isAnime {
                        if skipFillerPref { hideFiller = true }
                        if hideRecapsPref { hideRecaps = true }
                    }
                }
                rebuildAllCaches()
            }
            .onChange(of: isAnime) { _, nowAnime in
                if nowAnime {
                    hideFiller = skipFillerPref
                    hideRecaps = hideRecapsPref
                } else {
                    hideFiller = false
                    hideRecaps = false
                }
            }
            .onChange(of: skipFillerPref) { _, skip in
                if isAnime {
                    hideFiller = skip
                }
            }
            .onChange(of: hideRecapsPref) { _, hide in
                if isAnime {
                    hideRecaps = hide
                }
            }
            .onChange(of: EpisodesFingerprint(allSourceEpisodes)) { _, _ in
                rebuildAllCaches()
            }
            .onChange(of: EpisodesFingerprint(episodes)) { _, _ in
                if allEpisodes.isEmpty {
                    rebuildAllCaches()
                } else {
                    rebuildPoolCaches()
                }
            }
            .onChange(of: needsChunkLayout) { _, needed in
                if needed {
                    rebuildAllCaches()
                }
            }
            .onChange(of: progress) { _, _ in
                rebuildPoolCaches()
            }
            .onChange(of: currentPoolKey) { _, _ in
                rebuildPoolCaches()
            }
            .onChange(of: selectedSeason) { _, _ in page = nil }
            .onChange(of: order) { _, _ in page = nil }
            .onChange(of: reversed) { _, _ in page = 0 }
            .onChange(of: forceAiredSeasons) { _, _ in page = 0 }
            .onChange(of: activeOrderResult?.id) { _, _ in
                selectedOrderGroupIdx = 0
                page = nil
            }
    }

    @ViewBuilder
    private func seasonConfirmActions(pool: PoolStatesCache, chunkCache: ChunkLayoutCache) -> some View {
        if confirmingSeasonAction == .markWatched {
            let targets = seasonMarkWatchedTargets(pool: pool, absNums: chunkCache.absoluteNumbers)
            Button(
                PolarL10n.format(
                    "apple_detail.markEpisodesWatchedAction",
                    defaultValue: "Mark %1$lld Episodes Watched",
                    Int64(targets.count)
                )
            ) {
                triggerSeasonMarkWatched(targets)
            }
        } else {
            Button(PolarL10n.string("apple_detail.clearWatchProgress", defaultValue: "Clear Watch Progress"), role: .destructive) {
                PolarHaptics.warning()
                let targets = pool.progressEpisodes
                triggerSeasonMarkUnwatched(targets.isEmpty ? pool.basePool : targets)
            }
        }
        Button(L10n.Common.cancel, role: .cancel) {}
    }

    private func resolveSeasonLabel(activeChunk: EpisodeChunkGroup?) -> String {
        if let activeOrderResult, !activeOrderResult.groups.isEmpty {
            let safeIdx = min(max(0, selectedOrderGroupIdx), activeOrderResult.groups.count - 1)
            return activeOrderResult.groups[safeIdx].name
        }
        if isContinuousChunkMode {
            return activeChunk?.label ?? L10n.Detail.episodes
        }
        if order == .absolute {
            return PolarL10n.string("apple_detail.allEpisodes", defaultValue: "All Episodes")
        }
        return selectedSeason == 0 ? L10n.Media.specials : L10n.Media.seasonNumber(season: Int(selectedSeason))
    }

    private func episodeRangePicker(
        shelfList: [Episode],
        pageCount: Int,
        activePage: Int,
        absNums: [String: UInt32]
    ) -> some View {
        Menu {
            ForEach(0..<pageCount, id: \.self) { i in
                Button {
                    PolarHaptics.selection()
                    swapEdge = i >= activePage ? .trailing : .leading
                    withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) { page = i }
                } label: {
                    if i == activePage {
                        Label(rangeLabel(i, in: shelfList, absNums: absNums), systemImage: "checkmark")
                    } else {
                        Text(rangeLabel(i, in: shelfList, absNums: absNums))
                    }
                }
            }
        } label: {
            HStack(spacing: 6) {
                Text(rangeLabel(activePage, in: shelfList, absNums: absNums))
                    .monospacedDigit()
                Image(systemName: "chevron.down")
                    .font(.polar(10, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .font(.polar(13, weight: .semibold, relativeTo: .caption))
            .foregroundStyle(PolarColors.ink)
            .padding(.horizontal, 14)
            .frame(minHeight: 36)
            .background(PolarColors.titleFill, in: Capsule())
            .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
    }

    private func episodesOptionsMenu(
        chunkCache: ChunkLayoutCache,
        pool: PoolStatesCache,
        currentLayout: EpisodeLayoutChoice,
        seasonLabel: String
    ) -> some View {
        let layoutOptions: [EpisodeLayoutChoice] = allowGrid(poolCount: pool.basePool.count) ? [.row, .list, .grid] : [.row, .list]
        let watchedCount = pool.watchedInPool
        let hasFiller = pool.hasFiller
        let hasRecap = pool.hasRecap
        let unwatchedTargets = seasonMarkWatchedTargets(pool: pool, absNums: chunkCache.absoluteNumbers)
        let progressTargets = pool.progressEpisodes
        let controlsActive = hasActiveEpisodeControls(pool: pool)

        return Menu {
            Menu {
                ForEach(layoutOptions, id: \.self) { choice in
                    Button {
                        guard model.settings.episodeLayout != choice.rawValue else { return }
                        var next = model.settings
                        next.episodeLayout = choice.rawValue
                        swapEdge = PolarMotion.edge(from: currentLayout, to: choice, in: layoutOptions)
                        withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) { model.saveSettings(next) }
                    } label: {
                        let title = switch choice {
                        case .row: PolarL10n.string("apple_detail.layoutRow", defaultValue: "Row")
                        case .list: PolarL10n.string("apple_detail.layoutList", defaultValue: "List")
                        case .grid: PolarL10n.string("apple_detail.layoutGrid", defaultValue: "Grid")
                        }
                        if currentLayout == choice {
                            Label(title, systemImage: "checkmark")
                        } else {
                            Text(title)
                        }
                    }
                }
            } label: {
                Label(PolarL10n.string("apple_detail.layout", defaultValue: "Layout"), systemImage: "square.grid.2x2")
            }

            if isContinuousAnime || seasons.count > 1 || !episodeOrderOptions.isEmpty {
                Menu {
                    if isContinuousAnime {
                        let continuousTitle = PolarL10n.string(
                            "apple_detail.orderContinuousDefault",
                            defaultValue: "Continuous Episodes (Default)"
                        )
                        Button {
                            withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) {
                                forceAiredSeasons = false
                                order = .aired
                            }
                            onSelectEpisodeOrder?(nil)
                        } label: {
                            if activeOrderResult == nil && !forceAiredSeasons {
                                Label(continuousTitle, systemImage: "checkmark")
                            } else {
                                Text(continuousTitle)
                            }
                        }

                        if seasons.count > 1 {
                            let imdbSeasonsTitle = PolarL10n.string(
                                "apple_detail.orderImdbSeasonsAired",
                                defaultValue: "IMDb Seasons (Aired)"
                            )
                            Button {
                                withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) {
                                    forceAiredSeasons = true
                                    order = .aired
                                }
                                onSelectEpisodeOrder?(nil)
                            } label: {
                                if activeOrderResult == nil && forceAiredSeasons {
                                    Label(imdbSeasonsTitle, systemImage: "checkmark")
                                } else {
                                    Text(imdbSeasonsTitle)
                                }
                            }
                        }
                    } else {
                        let airedTitle = PolarL10n.string("apple_detail.orderAired", defaultValue: "Aired Order")
                        Button {
                            withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) { order = .aired }
                            onSelectEpisodeOrder?(nil)
                        } label: {
                            if activeOrderResult == nil && order == .aired {
                                Label(airedTitle, systemImage: "checkmark")
                            } else {
                                Text(airedTitle)
                            }
                        }

                        if seasons.count > 1 {
                            let continuousNumTitle = PolarL10n.string(
                                "apple_detail.orderContinuousNumbering",
                                defaultValue: "Continuous Numbering"
                            )
                            Button {
                                onSelectEpisodeOrder?(nil)
                                withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) { order = .absolute }
                            } label: {
                                if activeOrderResult == nil && order == .absolute {
                                    Label(continuousNumTitle, systemImage: "checkmark")
                                } else {
                                    Text(continuousNumTitle)
                                }
                            }
                        }
                    }

                    if !episodeOrderOptions.isEmpty {
                        Divider()
                        ForEach(episodeOrderOptions, id: \.id) { opt in
                            Button {
                                order = .aired
                                onSelectEpisodeOrder?(opt.id)
                            } label: {
                                if activeOrderResult?.id == opt.id {
                                    Label(opt.name, systemImage: "checkmark")
                                } else {
                                    Text(opt.name)
                                }
                            }
                        }
                    }
                } label: {
                    Label(PolarL10n.string("apple_detail.episodeOrder", defaultValue: "Episode Order"), systemImage: "list.number")
                }
            }

            Menu {
                let oldestTitle = PolarL10n.string("apple_detail.sortOldestFirst", defaultValue: "Oldest First")
                let newestTitle = PolarL10n.string("apple_detail.sortNewestFirst", defaultValue: "Newest First")
                Button {
                    withAnimation(reduceMotion ? nil : PolarMotion.snappy) { reversed = false }
                } label: {
                    if !reversed {
                        Label(oldestTitle, systemImage: "checkmark")
                    } else {
                        Text(oldestTitle)
                    }
                }
                Button {
                    withAnimation(reduceMotion ? nil : PolarMotion.snappy) { reversed = true }
                } label: {
                    if reversed {
                        Label(newestTitle, systemImage: "checkmark")
                    } else {
                        Text(newestTitle)
                    }
                }
            } label: {
                Label(PolarL10n.string("apple_detail.sort", defaultValue: "Sort"), systemImage: "arrow.up.arrow.down")
            }

            if watchedCount > 0 || hasFiller || hasRecap {
                Menu {
                    if watchedCount > 0 {
                        let hideWatchedTitle = PolarL10n.format(
                            "apple_detail.hideWatchedCount",
                            defaultValue: "Hide Watched (%1$lld)",
                            Int64(watchedCount)
                        )
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) { hideWatched.toggle() }
                        } label: {
                            if hideWatched {
                                Label(hideWatchedTitle, systemImage: "checkmark")
                            } else {
                                Text(hideWatchedTitle)
                            }
                        }
                    }
                    if hasFiller {
                        let hideFillerTitle = PolarL10n.string("apple_detail.hideFiller", defaultValue: "Hide Filler")
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) { hideFiller.toggle() }
                        } label: {
                            if hideFiller {
                                Label(hideFillerTitle, systemImage: "checkmark")
                            } else {
                                Text(hideFillerTitle)
                            }
                        }
                    }
                    if hasRecap {
                        let hideRecapsTitle = PolarL10n.string("apple_detail.hideRecaps", defaultValue: "Hide Recaps")
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) { hideRecaps.toggle() }
                        } label: {
                            if hideRecaps {
                                Label(hideRecapsTitle, systemImage: "checkmark")
                            } else {
                                Text(hideRecapsTitle)
                            }
                        }
                    }
                } label: {
                    Label(PolarL10n.string("apple_detail.filters", defaultValue: "Filters"), systemImage: "line.3.horizontal.decrease.circle")
                }
            }

            Menu {
                let blurStillsTitle = PolarL10n.string("apple_detail.blurUnwatchedStills", defaultValue: "Blur Unwatched Stills")
                let hideDescTitle = PolarL10n.string(
                    "apple_detail.hideUnwatchedDescriptions",
                    defaultValue: "Hide Unwatched Descriptions"
                )
                Button {
                    var next = model.settings
                    next.hideEpisodeThumbs.toggle()
                    model.saveSettings(next)
                } label: {
                    if model.settings.hideEpisodeThumbs {
                        Label(blurStillsTitle, systemImage: "checkmark")
                    } else {
                        Text(blurStillsTitle)
                    }
                }
                Button {
                    var next = model.settings
                    next.hideEpisodeDescriptions.toggle()
                    model.saveSettings(next)
                } label: {
                    if model.settings.hideEpisodeDescriptions {
                        Label(hideDescTitle, systemImage: "checkmark")
                    } else {
                        Text(hideDescTitle)
                    }
                }
            } label: {
                Label(PolarL10n.string("apple_detail.spoilers", defaultValue: "Spoilers"), systemImage: "eye.slash")
            }

            if onShowRatings != nil || !unwatchedTargets.isEmpty || !progressTargets.isEmpty {
                Divider()
            }

            if let onShowRatings {
                Button(action: onShowRatings) {
                    Label(PolarL10n.string("apple_detail.episodeRatings", defaultValue: "Episode Ratings"), systemImage: "chart.bar.fill")
                }
            }

            if !unwatchedTargets.isEmpty {
                Button {
                    if unwatchedTargets.count > 5 {
                        confirmingSeasonAction = .markWatched
                    } else {
                        triggerSeasonMarkWatched(unwatchedTargets)
                    }
                } label: {
                    Label(
                        PolarL10n.format("apple_detail.markSeasonWatchedAction", defaultValue: "Mark %1$@ Watched", seasonLabel),
                        systemImage: "checkmark.circle"
                    )
                }
            }

            if !progressTargets.isEmpty {
                Button(role: .destructive) {
                    confirmingSeasonAction = .markUnwatched
                } label: {
                    Label(
                        PolarL10n.format("apple_detail.markSeasonUnwatchedAction", defaultValue: "Mark %1$@ Unwatched", seasonLabel),
                        systemImage: "arrow.uturn.backward"
                    )
                }
            }
        } label: {
            Image(systemName: controlsActive ? "ellipsis.circle.fill" : "ellipsis.circle")
                .font(.polar(20, weight: .medium, relativeTo: .title3))
                .foregroundStyle(controlsActive ? PolarColors.ink : PolarColors.inkSecondary)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(PolarL10n.string("apple_detail.episodeOptionsAccessibility", defaultValue: "Episode options"))
    }

    @ViewBuilder
    private func episodesBody(
        chunkCache: ChunkLayoutCache,
        pool: PoolStatesCache,
        activeChunk: EpisodeChunkGroup?,
        visibleEpisodes: [Episode],
        currentLayout: EpisodeLayoutChoice,
        activePage: Int,
        searchActive: Bool,
        markUpTo: @escaping (Episode) -> (label: String, perform: () -> Void)?
    ) -> some View {
        let effectiveRatings = showRatings ? ratings : [:]
        let absNums = chunkCache.absoluteNumbers
        let activeDisplayNumbers: [String: UInt32]? = isContinuousNumbering ? absNums : nil
        let activeFlagNumbers: [String: UInt32]? = useAbsoluteFlags ? absNums : nil
        let showPrefix = searchActive && !isContinuousNumbering
        let cachedStates = pool.statesById
        switch currentLayout {
        case .row:
            EpisodeStrip(
                card: card,
                episodes: visibleEpisodes,
                displayNumbers: activeDisplayNumbers,
                flagNumbers: activeFlagNumbers,
                showSeasonPrefix: showPrefix,
                isSearchActive: searchActive,
                progress: progress,
                flags: flags,
                flagsBySeason: flagsBySeason,
                useAbsoluteFlags: useAbsoluteFlags,
                ratings: effectiveRatings,
                runtime: runtime,
                upNextId: upNextId,
                model: model,
                onPlay: onPlay,
                onChooseSource: onChooseSource,
                onDownload: onDownload,
                onToggleWatched: onToggleWatched,
                cachedStates: cachedStates,
                markUpToAction: markUpTo
            )
            .id("\(selectedSeason):\(activeChunk?.id ?? 0):\(selectedOrderGroupIdx):\(forceAiredSeasons):\(order.rawValue):\(activePage)")
        case .list:
            LazyVStack(alignment: .leading, spacing: 16) {
                ForEach(visibleEpisodes, id: \.id) { ep in
                    EpisodeListRow(
                        card: card,
                        episode: ep,
                        displayNumber: displayNumber(for: ep, absNums: absNums),
                        flagNumber: flagNumber(for: ep, absNums: absNums),
                        showSeasonPrefix: showPrefix,
                        progress: progress[ep.id],
                        flags: EpisodeFlagLookup.flagSet(
                            for: ep,
                            absoluteFlags: flags,
                            flagsBySeason: flagsBySeason,
                            useAbsoluteFlags: useAbsoluteFlags
                        ),
                        rating: effectiveRatings["\(ep.season):\(ep.episode)"],
                        runtime: runtime,
                        isUpNext: ep.id == upNextId,
                        model: model,
                        onPlay: onPlay,
                        onChooseSource: onChooseSource,
                        onDownload: onDownload,
                        onToggleWatched: onToggleWatched,
                        cachedState: cachedStates[ep.id],
                        markUpToAction: markUpTo
                    )
                }
            }
        case .grid:
            let activeChunkIsSpecials = activeChunk?.isSpecials ?? false
            let gridTotal = searchActive
                ? visibleEpisodes.count
                : ((isContinuousChunkMode && !activeChunkIsSpecials) ? chunkCache.regularCount : pool.basePool.count)
            let gridWatched: Int? = searchActive
                ? nil
                : ((isContinuousChunkMode && !activeChunkIsSpecials) ? pool.regularWatchedCount : pool.watchedInPool)
            EpisodeNumberGrid(
                episodes: visibleEpisodes,
                cardBackground: card.background,
                displayNumbers: activeDisplayNumbers,
                flagNumbers: activeFlagNumbers,
                showSeasonPrefix: showPrefix,
                totalCount: gridTotal,
                watchedTotal: gridWatched,
                progress: progress,
                flags: flags,
                flagsBySeason: flagsBySeason,
                useAbsoluteFlags: useAbsoluteFlags,
                ratings: effectiveRatings,
                upNextId: upNextId,
                model: model,
                onPlay: onPlay,
                onChooseSource: onChooseSource,
                onDownload: onDownload,
                onToggleWatched: onToggleWatched,
                cachedStates: cachedStates,
                markUpToAction: markUpTo
            )
        }
    }

    private func seasonPillLabel(_ title: String, icon: String = "chevron.down", active: Bool = false) -> some View {
        HStack(spacing: 7) {
            Text(title)
                .polarText(.chip)
                .monospacedDigit()
                .lineLimit(1)
            Image(systemName: icon)
                .font(.polar(11, weight: .bold, relativeTo: .caption2))
                .foregroundStyle(PolarColors.inkSecondary)
        }
        .foregroundStyle(PolarColors.ink)
        .padding(.horizontal, 16)
        .frame(minHeight: 38)
        .background(active ? PolarColors.fill4 : PolarColors.titleFill, in: Capsule())
        .overlay(Capsule().strokeBorder(active ? PolarColors.hairlineStrong : PolarColors.hairline, lineWidth: 0.75))
        .frame(minHeight: 44)
        .contentShape(Rectangle())
    }

    @ViewBuilder
    private func seasonChooser(
        chunkCache: ChunkLayoutCache,
        activeChunk: EpisodeChunkGroup?
    ) -> some View {
        let name: (UInt32) -> String = { $0 == 0 ? L10n.Media.specials : L10n.Media.seasonNumber(season: Int($0)) }
        if let activeOrderResult, !activeOrderResult.groups.isEmpty {
            let safeIdx = min(max(0, selectedOrderGroupIdx), activeOrderResult.groups.count - 1)
            if activeOrderResult.groups.count > 1 {
                Menu {
                    ForEach(Array(activeOrderResult.groups.enumerated()), id: \.offset) { idx, group in
                        Button {
                            guard idx != safeIdx else { return }
                            PolarHaptics.selection()
                            swapEdge = idx > safeIdx ? .trailing : .leading
                            withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) {
                                selectedOrderGroupIdx = idx
                                page = nil
                            }
                        } label: {
                            if idx == safeIdx {
                                Label(group.name, systemImage: "checkmark")
                            } else {
                                Text(group.name)
                            }
                        }
                    }
                } label: {
                    seasonPillLabel(activeOrderResult.groups[safeIdx].name)
                }
            } else {
                Text(activeOrderResult.groups[0].name)
                    .polarText(.headline)
                    .monospacedDigit()
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
            }
        } else if isContinuousChunkMode {
            let groups = chunkCache.groups
            let current = activeChunk ?? groups.first
            if groups.count > 1, let current {
                Menu {
                    ForEach(groups) { group in
                        Button {
                            guard group.id != current.id else { return }
                            PolarHaptics.selection()
                            let curIdx = groups.firstIndex(where: { $0.id == current.id }) ?? 0
                            let nextIdx = groups.firstIndex(where: { $0.id == group.id }) ?? 0
                            swapEdge = nextIdx > curIdx ? .trailing : .leading
                            withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) {
                                if let binding = selectedChunkId {
                                    binding.wrappedValue = group.id
                                } else {
                                    internalChunkId = group.id
                                }
                                page = nil
                            }
                        } label: {
                            if group.id == current.id {
                                Label(group.label, systemImage: "checkmark")
                            } else {
                                Text(group.label)
                            }
                        }
                    }
                } label: {
                    seasonPillLabel(current.label)
                }
            } else {
                Text(current?.label ?? L10n.Detail.episodes)
                    .polarText(.headline)
                    .monospacedDigit()
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
            }
        } else if order == .absolute {
            Button {
                PolarHaptics.selection()
                withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) { order = .aired }
            } label: {
                seasonPillLabel(
                    PolarL10n.string("apple_detail.allEpisodes", defaultValue: "All Episodes"),
                    icon: "xmark.circle.fill",
                    active: true
                )
            }
            .buttonStyle(PolarChipPressStyle())
            .accessibilityLabel(
                PolarL10n.string("apple_detail.allEpisodesSwitchBackAccessibility", defaultValue: "All Episodes, switch back to seasons")
            )
        } else if seasons.count > 1 {
            Menu {
                ForEach(seasons, id: \.self) { season in
                    Button {
                        guard season != selectedSeason else { return }
                        PolarHaptics.selection()
                        swapEdge = season > selectedSeason ? .trailing : .leading
                        withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) { selectedSeason = season }
                    } label: {
                        if season == selectedSeason {
                            Label(name(season), systemImage: "checkmark")
                        } else {
                            Text(name(season))
                        }
                    }
                }
            } label: {
                seasonPillLabel(name(selectedSeason))
            }
        } else {
            Text(seasons.first.map(name) ?? L10n.Detail.episodes)
                .polarText(.headline)
                .monospacedDigit()
                .foregroundStyle(PolarColors.ink)
                .lineLimit(1)
        }
    }

    private func headerRow(
        chunkCache: ChunkLayoutCache,
        pool: PoolStatesCache,
        activeChunk: EpisodeChunkGroup?,
        currentLayout: EpisodeLayoutChoice,
        seasonLabel: String
    ) -> some View {
        HStack(spacing: 6) {
            if searching {
                searchField
                    .transition(.opacity)
            } else {
                seasonChooser(chunkCache: chunkCache, activeChunk: activeChunk)
                    .fixedSize(horizontal: false, vertical: true)
                    .transition(.opacity)
            }
            Spacer(minLength: 8)
            HStack(spacing: 0) {
                if totalEpisodeCount > 12 || searching {
                    Button {
                        PolarHaptics.selection()
                        withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick) {
                            searching.toggle()
                            if !searching { query = "" }
                        }
                        searchFocused = searching
                    } label: {
                        Image(systemName: searching ? "xmark" : "magnifyingglass")
                            .font(.polar(16, weight: .semibold, relativeTo: .callout))
                            .foregroundStyle(searching ? PolarColors.ink : PolarColors.inkSecondary)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                            .contentTransition(.symbolEffect(.replace))
                    }
                    .buttonStyle(PolarIconPressStyle())
                    .accessibilityLabel(
                        searching
                            ? PolarL10n.string("apple_detail.closeEpisodeSearch", defaultValue: "Close episode search")
                            : PolarL10n.string("apple_detail.searchEpisodes", defaultValue: "Search episodes")
                    )
                }

                episodesOptionsMenu(chunkCache: chunkCache, pool: pool, currentLayout: currentLayout, seasonLabel: seasonLabel)
            }
            .fixedSize()
            .layoutPriority(1)
        }
    }

    private var searchField: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .font(.polar(13, weight: .semibold, relativeTo: .caption))
                .foregroundStyle(PolarColors.inkTertiary)
            TextField(PolarL10n.string("apple_detail.searchEpisodes", defaultValue: "Search episodes"), text: $query)
                .textFieldStyle(.plain)
                .polarText(.body)
                .foregroundStyle(PolarColors.ink)
                .focused($searchFocused)
                .submitLabel(.search)
                .autocorrectionDisabled()
            if !query.isEmpty {
                Button {
                    PolarHaptics.selection()
                    query = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.polar(14, weight: .medium, relativeTo: .caption))
                        .foregroundStyle(PolarColors.inkTertiary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(PolarL10n.string("apple_detail.clearSearchAccessibility", defaultValue: "Clear search"))
            }
        }
        .padding(.leading, 12)
        .padding(.trailing, query.isEmpty ? 12 : 0)
        .frame(minHeight: 44)
        .background(PolarColors.titleFill, in: RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.75)
        )
    }
}

/// Interactive download button for an episode row/card: starts download, pauses/resumes active downloads,
/// or plays/deletes completed offline files with confirmation.
struct EpisodeDownloadButton: View {
    let episode: Episode
    var displayNumber: UInt32? = nil
    @Bindable var model: AppModel
    var iconSize: CGFloat = 18
    var ink: Color = PolarColors.ink
    var onDownload: ((Episode) -> Void)?
    var onPlay: ((Episode) -> Void)?
    var onArtwork: Bool = false

    @Environment(\.polarAccent) private var accent
    @State private var confirmingDelete = false

    private var offline: OfflineDownload? {
        model.downloadForVideo(episode.id)
    }

    private var resolvedInk: Color {
        onArtwork ? PolarColors.onArtworkInk : ink
    }

    @ViewBuilder
    private func chrome<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        if onArtwork {
            content()
                .frame(width: 28, height: 28)
                .background(PolarColors.onArtworkScrim, in: Circle())
                .overlay(Circle().strokeBorder(PolarColors.onArtworkHairline, lineWidth: 0.75))
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        } else {
            content()
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
    }

    var body: some View {
        Group {
            if let offline {
                switch offline.state {
                case .downloading:
                    Button {
                        PolarHaptics.selection()
                        model.pauseDownload(id: offline.id)
                    } label: {
                        chrome {
                            ZStack {
                                Circle()
                                    .stroke(resolvedInk.opacity(0.24), lineWidth: 2)
                                Circle()
                                    .trim(from: 0, to: max(0.05, offline.progressFraction))
                                    .stroke(accent, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                                    .rotationEffect(.degrees(-90))
                                Image(systemName: "pause.fill")
                                    .font(.polar(8, weight: .bold, relativeTo: .caption2))
                                    .foregroundStyle(resolvedInk)
                            }
                            .frame(width: 20, height: 20)
                        }
                    }
                    .buttonStyle(PolarIconPressStyle())
                    .accessibilityLabel(
                        PolarL10n.format(
                            "apple_detail.pauseDownloadPercentAccessibility",
                            defaultValue: "Pause download, %1$lld percent",
                            Int64(Int(offline.progressFraction * 100))
                        )
                    )

                case .paused:
                    Button {
                        PolarHaptics.selection()
                        model.resumeDownload(id: offline.id)
                    } label: {
                        chrome {
                            Image(systemName: "arrow.clockwise.circle")
                                .font(.polar(iconSize, weight: .medium, relativeTo: .callout))
                                .foregroundStyle(resolvedInk)
                        }
                    }
                    .buttonStyle(PolarIconPressStyle())
                    .accessibilityLabel(PolarL10n.string("apple_detail.resumeDownloadAccessibility", defaultValue: "Resume download"))

                case .done:
                    Menu {
                        if let onPlay {
                            Button {
                                onPlay(episode)
                            } label: {
                                Label(PolarL10n.string("apple_detail.playOffline", defaultValue: "Play Offline"), systemImage: "play.fill")
                            }
                        }
                        Button(role: .destructive) {
                            confirmingDelete = true
                        } label: {
                            Label(PolarL10n.string("apple_detail.deleteDownload", defaultValue: "Delete Download"), systemImage: "trash")
                        }
                    } label: {
                        chrome {
                            Image(systemName: "arrow.down.circle.fill")
                                .font(.polar(iconSize, weight: .medium, relativeTo: .callout))
                                .foregroundStyle(onArtwork ? PolarColors.online : PolarColors.good)
                        }
                    }
                    .accessibilityLabel(
                        PolarL10n.string("apple_detail.downloadedManageAccessibility", defaultValue: "Downloaded, manage offline copy")
                    )

                case .failed:
                    Button {
                        PolarHaptics.selection()
                        model.deleteDownload(id: offline.id)
                        onDownload?(episode)
                    } label: {
                        chrome {
                            Image(systemName: "exclamationmark.arrow.circlepath")
                                .font(.polar(iconSize, weight: .medium, relativeTo: .callout))
                                .foregroundStyle(onArtwork ? Color(red: 1.0, green: 159.0 / 255.0, blue: 10.0 / 255.0) : PolarColors.warning)
                        }
                    }
                    .buttonStyle(PolarIconPressStyle())
                    .accessibilityLabel(PolarL10n.string("apple_detail.retryFailedDownloadAccessibility", defaultValue: "Retry failed download"))
                }
            } else {
                Button {
                    PolarHaptics.impact(.light)
                    onDownload?(episode)
                } label: {
                    chrome {
                        Image(systemName: "arrow.down.to.line")
                            .font(.polar(iconSize, weight: .medium, relativeTo: .callout))
                            .foregroundStyle(onArtwork ? PolarColors.onArtworkInk : PolarColors.inkSecondary)
                    }
                }
                .buttonStyle(PolarIconPressStyle())
                .accessibilityLabel(
                    PolarL10n.format(
                        "apple_detail.downloadEpisodeNumberAccessibility",
                        defaultValue: "Download episode %1$lld",
                        Int64(displayNumber ?? episode.episode)
                    )
                )
            }
        }
        .confirmationDialog(
            PolarL10n.string("apple_detail.deleteOfflineEpisodeConfirmTitle", defaultValue: "Delete Offline Episode?"),
            isPresented: $confirmingDelete,
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_detail.deleteDownload", defaultValue: "Delete Download"), role: .destructive) {
                PolarHaptics.warning()
                model.deleteDownload(id: episode.id)
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        }
    }
}

/// Shared episode context menu across Row, List, and Grid layouts.
@MainActor
@ViewBuilder
private func episodeContextMenuItems(
    episode: Episode,
    displayNumber: UInt32? = nil,
    state: EpisodeState,
    model: AppModel,
    onPlay: @escaping (Episode) -> Void,
    onChooseSource: ((Episode) -> Void)?,
    onDownload: ((Episode) -> Void)?,
    onToggleWatched: ((Episode, Bool) -> Void)?,
    markUpToAction: ((Episode) -> (label: String, perform: () -> Void)?)? = nil
) -> some View {
    let offline = model.downloadForVideo(episode.id)
    let epNum = displayNumber ?? episode.episode
    if !state.unreleased {
        Button {
            onPlay(episode)
        } label: {
            Label(
                offline?.state == .done
                    ? PolarL10n.string("apple_detail.playOffline", defaultValue: "Play Offline")
                    : (state.inProgress
                        ? PolarL10n.format("apple_detail.resumeEpisodeNumber", defaultValue: "Resume Episode %1$lld", Int64(epNum))
                        : PolarL10n.format("apple_detail.playEpisodeNumber", defaultValue: "Play Episode %1$lld", Int64(epNum))),
                systemImage: "play.fill"
            )
        }

        if let onChooseSource {
            Button {
                onChooseSource(episode)
            } label: {
                Label(
                    PolarL10n.string("apple_detail.chooseSourceEllipsis", defaultValue: "Choose Source…"),
                    systemImage: "square.stack.3d.up"
                )
            }
        }

        if let onToggleWatched {
            Button {
                onToggleWatched(episode, !state.watched)
            } label: {
                Label(
                    state.watched ? L10n.Detail.markUnwatched : L10n.Detail.markWatched,
                    systemImage: state.watched ? "eye.slash" : "checkmark.circle"
                )
            }
        }

        if let markUpTo = markUpToAction?(episode) {
            Button {
                markUpTo.perform()
            } label: {
                Label(markUpTo.label, systemImage: "checklist.checked")
            }
        }

        if let offline {
            Divider()
            if offline.state == .downloading {
                Button {
                    model.pauseDownload(id: offline.id)
                } label: {
                    Label(PolarL10n.string("apple_detail.pauseDownload", defaultValue: "Pause Download"), systemImage: "pause.circle")
                }
            } else if offline.state == .paused {
                Button {
                    model.resumeDownload(id: offline.id)
                } label: {
                    Label(PolarL10n.string("apple_detail.resumeDownload", defaultValue: "Resume Download"), systemImage: "play.circle")
                }
            } else if offline.state == .failed, let onDownload {
                Button {
                    PolarHaptics.selection()
                    model.deleteDownload(id: offline.id)
                    onDownload(episode)
                } label: {
                    Label(
                        PolarL10n.string("apple_detail.downloadFailedRetry", defaultValue: "Download Failed · Retry"),
                        systemImage: "exclamationmark.arrow.circlepath"
                    )
                }
            }
            Button(role: .destructive) {
                PolarHaptics.warning()
                model.deleteDownload(id: offline.id)
            } label: {
                Label(PolarL10n.string("apple_detail.removeDownload", defaultValue: "Remove Download"), systemImage: "trash")
            }
        } else if let onDownload {
            Divider()
            Button {
                onDownload(episode)
            } label: {
                Label(PolarL10n.string("apple_detail.downloadEpisode", defaultValue: "Download Episode"), systemImage: "arrow.down.to.line")
            }
        }
    }
}

/// Filler and Recap, as small outlined marks after the episode's name.
struct EpisodeBadges: View {
    let filler: Bool
    let recap: Bool

    var body: some View {
        HStack(spacing: 4) {
            if filler { mark(L10n.Anime.filler, color: EpisodeFlagColors.filler) }
            if recap { mark(L10n.Anime.recap, color: EpisodeFlagColors.recap) }
        }
        .fixedSize()
    }

    private func mark(_ text: String, color: Color) -> some View {
        let isArabic = PolarL10n.isArabicScriptActive
        return Text(isArabic ? text : text.uppercased())
            .font(.polar(9, weight: .bold, relativeTo: .caption2))
            .tracking(isArabic ? 0 : 0.4)
            .foregroundStyle(color)
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .overlay(RoundedRectangle(cornerRadius: 3, style: .continuous).strokeBorder(color.opacity(0.72), lineWidth: 0.8))
    }
}

/// IMDb's rating for an episode: quiet monochrome pill by default, or color-coded when `ratingColors` is on.
struct EpisodeRatingTag: View {
    let rating: Double
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.colorScheme) private var colorScheme

    private var neutralStarColor: Color {
        colorScheme == .light ? Color(hex: 0xA67600) : PolarColors.imdbGold
    }

    var body: some View {
        HStack(spacing: 3) {
            Image(systemName: "star.fill")
                .font(.polar(8, weight: .bold, relativeTo: .caption2))
                .foregroundStyle(cardStyle.ratingColors ? RatingScale.ink(rating) : neutralStarColor)
            Text(RatingScale.format(rating))
                .font(.polar(11, weight: .bold, relativeTo: .caption2).monospacedDigit())
                .foregroundStyle(cardStyle.ratingColors ? RatingScale.ink(rating) : PolarColors.ink)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 2.5)
        .background(
            cardStyle.ratingColors ? RatingScale.fill(rating) : PolarColors.fill2,
            in: RoundedRectangle(cornerRadius: PolarRadii.ageChip, style: .continuous)
        )
        .fixedSize()
        .accessibilityLabel(PolarL10n.format("apple_detail.imdbScoreAccessibility", defaultValue: "IMDb %1$@", RatingScale.format(rating)))
    }
}

/// The still with its play ring, 22pt watched badge, runtime over bottom gradient, up-next tag, and progress.
private struct EpisodeStill: View {
    let url: String?
    let fallback: String?
    let width: CGFloat
    let height: CGFloat
    let state: EpisodeState
    let ring: CGFloat
    var isUpNext: Bool = false
    var runtimeLabel: String? = nil
    @Environment(\.polarSpoilers) private var spoilers

    private var shouldBlur: Bool {
        spoilers.blurStills && !state.watched
    }

    private var showsBottomGradient: Bool {
        !state.unreleased && (runtimeLabel != nil || state.inProgress)
    }

    private var stillMaxPixelSize: Int {
        if width <= 150 { return 320 }
        if width <= 200 { return 480 }
        return 640
    }

    @ViewBuilder
    private var artworkLayer: some View {
        let base = PolarImage(
            url: url ?? fallback,
            fallbackURL: url != nil ? fallback : nil,
            maxPixelSize: stillMaxPixelSize,
            spoilerBlur: shouldBlur
        )
        .frame(width: width, height: height)

        if state.unreleased {
            base
                .saturation(0.35)
                .overlay(Color.black.opacity(0.20).allowsHitTesting(false))
                .clipped()
        } else if shouldBlur {
            base
                .overlay(Color.black.opacity(0.22).allowsHitTesting(false))
                .clipped()
        } else {
            base.clipped()
        }
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
        ZStack {
            artworkLayer

            if showsBottomGradient {
                LinearGradient(
                    colors: [.clear, Color.black.opacity(0.28), Color.black.opacity(0.68)],
                    startPoint: .center,
                    endPoint: .bottom
                )
                .allowsHitTesting(false)
            }

            if state.unreleased {
                Text(state.releaseDate.map { EpisodeState.formatShortDate($0) } ?? PolarL10n.string("apple_detail.soon", defaultValue: "Soon"))
                    .font(.polar(11.5, weight: .bold, relativeTo: .caption).monospacedDigit())
                    .foregroundStyle(PolarColors.onArtworkInk)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(PolarColors.onArtworkScrim, in: Capsule())
                    .overlay(Capsule().strokeBorder(PolarColors.onArtworkHairline, lineWidth: 0.75))
                    .dynamicTypeSize(...DynamicTypeSize.accessibility2)
            } else {
                Circle()
                    .fill(Color.black.opacity(0.48))
                    .frame(width: ring, height: ring)
                    .overlay(
                        Image(systemName: "play.fill")
                            .font(.polar(ring * 0.38, weight: .bold, relativeTo: .caption))
                            .foregroundStyle(PolarColors.onArtworkInk)
                            .offset(x: ring * 0.04)
                    )
                    .overlay(Circle().strokeBorder(PolarColors.onArtworkInk.opacity(0.84), lineWidth: 1.2))
                    .accessibilityHidden(true)
            }

            if state.watched {
                ZStack {
                    Circle()
                        .fill(PolarColors.onArtworkPillLight)
                        .frame(width: 22, height: 22)
                        .overlay(Circle().strokeBorder(Color.black.opacity(0.18), lineWidth: 0.75))
                    Image(systemName: "checkmark")
                        .font(.polar(10.5, weight: .bold, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.onArtworkPillInk)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .padding(8)
                .accessibilityHidden(true)
            } else if isUpNext && !state.unreleased {
                let isArabic = PolarL10n.isArabicScriptActive
                let upNextText = L10n.Player.upNext
                Text(isArabic ? upNextText : upNextText.uppercased())
                    .font(.polar(9.5, weight: .heavy, relativeTo: .caption2))
                    .tracking(isArabic ? 0 : 0.5)
                    .foregroundStyle(PolarColors.onArtworkPillInk)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2.5)
                    .background(PolarColors.onArtworkPillLight, in: Capsule())
                    .overlay(Capsule().strokeBorder(Color.black.opacity(0.18), lineWidth: 0.75))
                    .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .padding(8)
                    .accessibilityHidden(true)
            }

            if !state.unreleased, let runtimeLabel, !runtimeLabel.isEmpty {
                Text(runtimeLabel)
                    .font(.polar(12.5, weight: .semibold, relativeTo: .caption).monospacedDigit())
                    .foregroundStyle(PolarColors.onArtworkInk)
                    .lineLimit(1)
                    .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
                    .padding(.leading, 8)
                    .padding(.bottom, state.inProgress ? 14 : 8)
                    .accessibilityHidden(true)
            }

            if state.inProgress {
                let clamped = min(max(state.fraction, 0.04), 1.0)
                VStack {
                    Spacer()
                    Capsule()
                        .fill(Color.white.opacity(0.28))
                        .overlay(alignment: .leading) {
                            Capsule()
                                .fill(PolarColors.progress)
                                .scaleEffect(x: clamped, y: 1, anchor: .leading)
                        }
                        .clipShape(Capsule())
                        .frame(height: 3.5)
                        .padding(.horizontal, 8)
                        .padding(.bottom, 6)
                }
                .accessibilityHidden(true)
            }
        }
        .frame(width: width, height: height)
        .clipShape(shape)
        .overlay(
            shape.strokeBorder(
                PolarColors.onArtworkHairline.opacity(isUpNext ? 1.0 : 0.55),
                lineWidth: 1
            )
        )
    }
}

private func stillRuntimeText(state: EpisodeState, progress: Resume?, runtime: String?) -> String? {
    guard !state.unreleased else { return nil }
    if state.inProgress, let progress {
        let secs = max(0, progress.duration - progress.position)
        let mins = Int(secs / 60)
        return mins > 0
            ? PolarL10n.format("apple_detail.minutesLeft", defaultValue: "%1$lldm left", Int64(mins))
            : PolarL10n.string("apple_detail.lessThanMinuteLeft", defaultValue: "<1m left")
    }
    if let runtime, !runtime.isEmpty {
        return runtime
    }
    return nil
}

func episodeMeta(_ ep: Episode, state: EpisodeState, progress: Resume?, runtime: String?) -> String {
    if state.unreleased {
        return state.releaseDate.map { L10n.Detail.comingDate(date: EpisodeState.formatShortDate($0)) }
            ?? PolarL10n.string("apple_detail.notYetReleased", defaultValue: "Not yet released")
    }
    if state.soon, let d = state.releaseDate {
        return L10n.Detail.airsDate(date: EpisodeState.formatShortDate(d))
    }
    if state.inProgress, let progress {
        let left = max(0, Int((progress.duration - progress.position) / 60))
        return left > 0
            ? PolarL10n.format("apple_detail.minutesLeft", defaultValue: "%1$lldm left", Int64(left))
            : PolarL10n.string("apple_detail.lessThanMinuteLeft", defaultValue: "<1m left")
    }
    if state.watched {
        return runtime.map { PolarL10n.format("apple_detail.watchedWithRuntime", defaultValue: "Watched · %1$@", $0) }
            ?? PolarL10n.string("apple_detail.watched", defaultValue: "Watched")
    }
    return runtime ?? ""
}

struct EpisodeListRow: View {
    @Environment(\.polarSpoilers) private var spoilers
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    let card: Card
    let episode: Episode
    var displayNumber: UInt32? = nil
    var flagNumber: UInt32? = nil
    var showSeasonPrefix: Bool = false
    let progress: Resume?
    let flags: EpisodeFlagSet
    let rating: Double?
    let runtime: String?
    var isUpNext: Bool = false
    @Bindable var model: AppModel
    let onPlay: (Episode) -> Void
    var onChooseSource: ((Episode) -> Void)? = nil
    var onDownload: ((Episode) -> Void)? = nil
    var onToggleWatched: ((Episode, Bool) -> Void)? = nil
    var cachedState: EpisodeState? = nil
    var markUpToAction: ((Episode) -> (label: String, perform: () -> Void)?)? = nil

    private var isRegular: Bool { horizontalSizeClass == .regular && verticalSizeClass != .compact }
    private var stillWidth: CGFloat { isRegular ? 184 : 140 }
    private var stillHeight: CGFloat { isRegular ? 104 : 79 }

    var body: some View {
        let ep = episode
        let state = cachedState ?? EpisodeState(ep, progress: progress)
        let num = displayNumber ?? ep.episode
        let flagNum = flagNumber ?? ep.episode
        let prefix = showSeasonPrefix ? "S\(ep.season):E\(ep.episode) · " : "\(num). "
        let titleLabel = "\(prefix)\(ep.title.isEmpty ? L10n.Media.episodeNumber(episode: Int(num)) : ep.title)"
        let meta = episodeMeta(ep, state: state, progress: progress, runtime: runtime)
        let isFiller = ep.season > 0 && flags.filler.contains(flagNum)
        let isRecap = ep.season > 0 && flags.recap.contains(flagNum)
        let accessibilitySummary = [
            state.unreleased
                ? titleLabel
                : PolarL10n.format("apple_detail.playTitleAccessibility", defaultValue: "Play %1$@", titleLabel),
            meta,
            rating.map { PolarL10n.format("apple_detail.imdbScoreAccessibility", defaultValue: "IMDb %1$@", RatingScale.format($0)) } ?? "",
            isFiller ? L10n.Anime.filler : "",
            isRecap ? L10n.Anime.recap : "",
        ].filter { !$0.isEmpty }.joined(separator: ", ")

        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 12) {
                Button {
                    PolarHaptics.impact(.light)
                    onPlay(ep)
                } label: {
                    HStack(alignment: .center, spacing: 12) {
                        EpisodeStill(
                            url: ep.thumbnail,
                            fallback: card.background,
                            width: stillWidth,
                            height: stillHeight,
                            state: state,
                            ring: isRegular ? 38 : 32,
                            isUpNext: isUpNext,
                            runtimeLabel: stillRuntimeText(state: state, progress: progress, runtime: runtime)
                        )

                        VStack(alignment: .leading, spacing: 4) {
                            Text(titleLabel)
                                .polarText(.headline)
                                .monospacedDigit()
                                .foregroundStyle(state.unreleased ? PolarColors.inkSecondary : PolarColors.ink)
                                .lineLimit(2)
                                .multilineTextAlignment(.leading)

                            HStack(spacing: 6) {
                                if !meta.isEmpty {
                                    Text(meta)
                                        .font(.polar(12, weight: .medium, relativeTo: .caption).monospacedDigit())
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .lineLimit(1)
                                }
                                if let rating {
                                    EpisodeRatingTag(rating: rating)
                                        .layoutPriority(1)
                                }
                                if isFiller || isRecap {
                                    EpisodeBadges(filler: isFiller, recap: isRecap)
                                        .layoutPriority(1)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(state.unreleased)
                .accessibilityLabel(accessibilitySummary)

                if !state.unreleased {
                    EpisodeDownloadButton(
                        episode: ep,
                        displayNumber: num,
                        model: model,
                        iconSize: 19,
                        ink: PolarColors.ink,
                        onDownload: onDownload,
                        onPlay: onPlay
                    )
                }
            }

            if let overview = ep.overview, !overview.isEmpty, !(spoilers.hideOverviews && !state.watched) {
                Text(overview)
                    .font(.polar(12.5, weight: .regular, relativeTo: .footnote))
                    .lineSpacing(2)
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
            }
        }
        .padding(.horizontal, isUpNext ? 8 : 0)
        .padding(.vertical, isUpNext ? 10 : 2)
        .background(
            isUpNext ? PolarColors.fill2 : .clear,
            in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
        )
        .padding(.horizontal, isUpNext ? -8 : 0)
        .opacity(state.unreleased ? 0.68 : 1)
        .contentShape(Rectangle())
        .hoverEffect(.highlight)
        .contextMenu {
            episodeContextMenuItems(
                episode: ep,
                displayNumber: num,
                state: state,
                model: model,
                onPlay: onPlay,
                onChooseSource: onChooseSource,
                onDownload: onDownload,
                onToggleWatched: onToggleWatched,
                markUpToAction: markUpToAction
            )
        }
    }
}

/// A season side by side (Polarity's own layout), opening on the episode you're up to.
struct EpisodeStrip: View {
    @Environment(\.polarSpoilers) private var spoilers
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    let card: Card
    let episodes: [Episode]
    var displayNumbers: [String: UInt32]? = nil
    var flagNumbers: [String: UInt32]? = nil
    var showSeasonPrefix: Bool = false
    var isSearchActive: Bool = false
    let progress: [String: Resume]
    let flags: EpisodeFlagSet
    var flagsBySeason: [UInt32: EpisodeFlagSet] = [:]
    var useAbsoluteFlags: Bool = false
    let ratings: [String: Double]
    let runtime: String?
    let upNextId: String?
    @Bindable var model: AppModel
    let onPlay: (Episode) -> Void
    var onChooseSource: ((Episode) -> Void)? = nil
    var onDownload: ((Episode) -> Void)? = nil
    var onToggleWatched: ((Episode, Bool) -> Void)? = nil
    var cachedStates: [String: EpisodeState]? = nil
    var markUpToAction: ((Episode) -> (label: String, perform: () -> Void)?)? = nil

    private var isRegular: Bool { horizontalSizeClass == .regular && verticalSizeClass != .compact }
    private var cardWidth: CGFloat { isRegular ? 264 : 230 }
    private var stillHeight: CGFloat { isRegular ? 148 : 129 }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: isRegular ? 14 : 12) {
                    ForEach(episodes, id: \.id) { ep in
                        episodeCard(ep).id(ep.id)
                    }
                }
                .scrollTargetLayout()
            }
            .polarImmediateScrollTouches()
            .scrollTargetBehavior(.viewAligned)
            .scrollDismissesKeyboard(.interactively)
            .onAppear {
                if !isSearchActive, let upNextId, episodes.contains(where: { $0.id == upNextId }) {
                    proxy.scrollTo(upNextId, anchor: .leading)
                }
            }
            .onChange(of: upNextId) { _, nextId in
                guard !isSearchActive, let nextId, episodes.contains(where: { $0.id == nextId }) else { return }
                if reduceMotion {
                    proxy.scrollTo(nextId, anchor: .leading)
                } else {
                    withAnimation(PolarMotion.snappy) {
                        proxy.scrollTo(nextId, anchor: .leading)
                    }
                }
            }
        }
    }

    private func episodeCard(_ ep: Episode) -> some View {
        let p = progress[ep.id]
        let state = cachedStates?[ep.id] ?? EpisodeState(ep, progress: p)
        let rating = ratings["\(ep.season):\(ep.episode)"]
        let num = displayNumbers?[ep.id] ?? ep.episode
        let isUpNext = ep.id == upNextId
        let codeLabel = showSeasonPrefix ? "S\(ep.season)E\(ep.episode)" : "\(num)"
        let epTitle = ep.title.isEmpty ? L10n.Media.episodeNumber(episode: Int(num)) : ep.title
        let flagNum = flagNumbers?[ep.id] ?? ep.episode
        let isFiller = EpisodeFlagLookup.isFiller(
            episode: ep,
            flagNumber: flagNum,
            absoluteFlags: flags,
            flagsBySeason: flagsBySeason,
            useAbsoluteFlags: useAbsoluteFlags
        )
        let isRecap = EpisodeFlagLookup.isRecap(
            episode: ep,
            flagNumber: flagNum,
            absoluteFlags: flags,
            flagsBySeason: flagsBySeason,
            useAbsoluteFlags: useAbsoluteFlags
        )
        let meta = [
            episodeMeta(ep, state: state, progress: p, runtime: runtime),
            !state.unreleased && !state.soon ? state.releaseDate.map { EpisodeState.formatFullDate($0) } : nil,
        ].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")

        let a11yLabel = [
            state.unreleased
                ? PolarL10n.format("apple_detail.episodeCodeTitleAccessibility", defaultValue: "Episode %1$@, %2$@", codeLabel, epTitle)
                : PolarL10n.format("apple_detail.playEpisodeCodeTitleAccessibility", defaultValue: "Play episode %1$@, %2$@", codeLabel, epTitle),
            isUpNext && !state.unreleased ? L10n.Player.upNext : "",
            meta,
            rating.map { PolarL10n.format("apple_detail.imdbScoreAccessibility", defaultValue: "IMDb %1$@", RatingScale.format($0)) } ?? "",
            isFiller ? L10n.Anime.filler : "",
            isRecap ? L10n.Anime.recap : "",
        ].filter { !$0.isEmpty }.joined(separator: ", ")

        return ZStack(alignment: .topTrailing) {
            // Single combined Play button wrapping still + title + meta + overview
            // so VoiceOver presents one clean Play target per episode card.
            Button {
                PolarHaptics.impact(.light)
                onPlay(ep)
            } label: {
                VStack(alignment: .leading, spacing: 8) {
                    EpisodeStill(
                        url: ep.thumbnail,
                        fallback: card.background,
                        width: cardWidth,
                        height: stillHeight,
                        state: state,
                        ring: 38,
                        isUpNext: isUpNext,
                        runtimeLabel: stillRuntimeText(state: state, progress: p, runtime: runtime)
                    )

                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(codeLabel)
                            .font(.polar(13.5, weight: .bold, relativeTo: .subheadline).monospacedDigit())
                            .foregroundStyle(isUpNext ? PolarColors.ink : PolarColors.inkTertiary)
                        Text(epTitle)
                            .polarText(.headline)
                            .foregroundStyle(state.unreleased ? PolarColors.inkSecondary : PolarColors.ink)
                            .lineLimit(1)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)

                    HStack(spacing: 6) {
                        if !meta.isEmpty {
                            Text(meta)
                                .font(.polar(12, weight: .medium, relativeTo: .caption).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                        }
                        if let rating {
                            EpisodeRatingTag(rating: rating)
                                .layoutPriority(1)
                        }
                        if isFiller || isRecap {
                            EpisodeBadges(filler: isFiller, recap: isRecap)
                                .layoutPriority(1)
                        }
                    }

                    if let overview = ep.overview, !overview.isEmpty, !(spoilers.hideOverviews && !state.watched) {
                        Text(overview)
                            .font(.polar(12.5, weight: .regular, relativeTo: .footnote))
                            .lineSpacing(2)
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                    }
                }
                .frame(width: cardWidth, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(PolarCardPressStyle())
            .disabled(state.unreleased)
            .accessibilityLabel(a11yLabel)

            if !state.unreleased {
                EpisodeDownloadButton(
                    episode: ep,
                    displayNumber: num,
                    model: model,
                    iconSize: 13,
                    ink: PolarColors.onArtworkInk,
                    onDownload: onDownload,
                    onPlay: onPlay,
                    onArtwork: true
                )
            }
        }
        .opacity(state.unreleased ? 0.68 : 1)
        .hoverEffect(.highlight)
        .contextMenu {
            episodeContextMenuItems(
                episode: ep,
                displayNumber: num,
                state: state,
                model: model,
                onPlay: onPlay,
                onChooseSource: onChooseSource,
                onDownload: onDownload,
                onToggleWatched: onToggleWatched,
                markUpToAction: markUpToAction
            )
        }
    }
}

/// The compact numbered grid for long runs (desk/EpisodeGrid.tsx): a tile per episode, coloured by where it
/// stands, with what's watched, the fillers and the order to hand. A long press previews the episode.
struct EpisodeNumberGrid: View {
    let episodes: [Episode]
    var cardBackground: String? = nil
    var displayNumbers: [String: UInt32]? = nil
    var flagNumbers: [String: UInt32]? = nil
    var showSeasonPrefix: Bool = false
    let totalCount: Int
    var watchedTotal: Int? = nil
    let progress: [String: Resume]
    let flags: EpisodeFlagSet
    var flagsBySeason: [UInt32: EpisodeFlagSet] = [:]
    var useAbsoluteFlags: Bool = false
    let ratings: [String: Double]
    let upNextId: String?
    @Bindable var model: AppModel
    let onPlay: (Episode) -> Void
    var onChooseSource: ((Episode) -> Void)? = nil
    var onDownload: ((Episode) -> Void)? = nil
    var onToggleWatched: ((Episode, Bool) -> Void)? = nil
    var cachedStates: [String: EpisodeState]? = nil
    var markUpToAction: ((Episode) -> (label: String, perform: () -> Void)?)? = nil

    @Environment(\.polarAccent) private var accent
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let now = Date()
        let states: [String: EpisodeState] = cachedStates ?? Dictionary(
            episodes.map { ($0.id, EpisodeState($0, progress: progress[$0.id], now: now)) },
            uniquingKeysWith: { first, _ in first }
        )
        let stateFor: (Episode) -> EpisodeState = { ep in
            states[ep.id] ?? EpisodeState(ep, progress: progress[ep.id], now: now)
        }
        let summary: (watched: Int, filler: Int, recap: Int, upcoming: Int, hasUpNext: Bool) = {
            var watchedCount = 0
            var fillerCount = 0
            var recapCount = 0
            var upcomingCount = 0
            var foundUpNext = false
            for ep in episodes {
                let st = stateFor(ep)
                if watchedTotal == nil && st.watched { watchedCount += 1 }
                if st.unreleased { upcomingCount += 1 }
                if let upNextId, ep.id == upNextId { foundUpNext = true }
                if ep.season > 0 {
                    let flagNum = flagNumbers?[ep.id] ?? ep.episode
                    let flagSet = EpisodeFlagLookup.flagSet(
                        for: ep,
                        absoluteFlags: flags,
                        flagsBySeason: flagsBySeason,
                        useAbsoluteFlags: useAbsoluteFlags
                    )
                    if flagSet.filler.contains(flagNum) { fillerCount += 1 }
                    if flagSet.recap.contains(flagNum) { recapCount += 1 }
                }
            }
            return (watchedTotal ?? watchedCount, fillerCount, recapCount, upcomingCount, foundUpNext)
        }()
        let watched = summary.watched
        let fillerCount = summary.filler
        let recapCount = summary.recap
        let upcoming = summary.upcoming
        let hasUpNext = summary.hasUpNext

        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                if watched > 0 {
                    Text(
                        PolarL10n.format(
                            "apple_detail.watchedProgressCount",
                            defaultValue: "%1$@ / %2$@ watched",
                            PolarL10n.shared.formatNumber(watched),
                            PolarL10n.shared.formatNumber(totalCount)
                        )
                    )
                        .font(.polar(13, weight: .semibold, relativeTo: .caption).monospacedDigit())
                        .foregroundStyle(PolarColors.ink)
                    let watchedRatio = min(max(Double(watched) / Double(max(totalCount, 1)), 0), 1)
                    Capsule()
                        .fill(PolarColors.titleFill)
                        .overlay(alignment: .leading) {
                            Capsule()
                                .fill(accent)
                                .scaleEffect(x: watchedRatio, y: 1, anchor: .leading)
                        }
                        .clipShape(Capsule())
                        .frame(width: 70, height: 4)
                } else {
                    Text(
                        PolarL10n.format(
                            "apple_detail.episodeCountLower",
                            defaultValue: "%1$lld episodes",
                            Int64(totalCount)
                        )
                    )
                        .font(.polar(13, weight: .semibold, relativeTo: .caption).monospacedDigit())
                        .foregroundStyle(PolarColors.ink)
                }
                Spacer(minLength: 4)
            }

            LazyVGrid(columns: [GridItem(.adaptive(minimum: 50, maximum: 64), spacing: 7)], spacing: 7) {
                ForEach(episodes, id: \.id) { ep in
                    tile(ep, state: stateFor(ep))
                }
            }

            legend(
                upNext: hasUpNext,
                watched: watched > 0,
                filler: fillerCount,
                recap: recapCount,
                upcoming: upcoming > 0
            )
        }
    }

    private func tile(_ ep: Episode, state: EpisodeState) -> some View {
        let isUpNext = ep.id == upNextId
        let flagNum = flagNumbers?[ep.id] ?? ep.episode
        let filler = EpisodeFlagLookup.isFiller(
            episode: ep,
            flagNumber: flagNum,
            absoluteFlags: flags,
            flagsBySeason: flagsBySeason,
            useAbsoluteFlags: useAbsoluteFlags
        )
        let recap = EpisodeFlagLookup.isRecap(
            episode: ep,
            flagNumber: flagNum,
            absoluteFlags: flags,
            flagsBySeason: flagsBySeason,
            useAbsoluteFlags: useAbsoluteFlags
        )
        let num = displayNumbers?[ep.id] ?? ep.episode
        let tileLabel = showSeasonPrefix ? "S\(ep.season)E\(ep.episode)" : "\(num)"
        let offline = model.downloadForVideo(ep.id)
        let fill: Color = isUpNext ? PolarColors.pillLight : state.watched ? PolarColors.fill1 : PolarColors.titleFill
        let watchedTextColor: Color = colorScheme == .light ? PolarColors.inkSecondary : PolarColors.inkTertiary
        let textColor: Color = isUpNext ? PolarColors.pillInk : (state.watched ? watchedTextColor : PolarColors.ink)

        return Button {
            PolarHaptics.impact(.light)
            onPlay(ep)
        } label: {
            ZStack {
                RoundedRectangle(cornerRadius: 8, style: .continuous).fill(fill)
                if state.unreleased {
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(PolarColors.inkTertiary, style: StrokeStyle(lineWidth: 1, dash: [3, 3]))
                } else if !isUpNext {
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(PolarColors.hairline, lineWidth: 0.75)
                }
                Text(tileLabel)
                    .font(.polar(showSeasonPrefix ? 12 : 15, weight: .bold, relativeTo: .subheadline).monospacedDigit())
                    .foregroundStyle(textColor)
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
                    .padding(.horizontal, showSeasonPrefix ? 3 : 2)
                if state.watched && !isUpNext {
                    Image(systemName: "checkmark")
                        .font(.polar(8, weight: .heavy, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
                        .padding(4)
                }
                if filler || recap {
                    Circle()
                        .fill(filler ? EpisodeFlagColors.filler : EpisodeFlagColors.recap)
                        .frame(width: 6, height: 6)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        .padding(5)
                }
                if let offline {
                    let badgeIcon: String = switch offline.state {
                    case .done: "arrow.down.circle.fill"
                    case .downloading: "arrow.down.circle"
                    case .paused: "pause.circle.fill"
                    case .failed: "exclamationmark.circle.fill"
                    }
                    let badgeTint: Color = switch offline.state {
                    case .done: isUpNext ? PolarColors.pillInk : PolarColors.good
                    case .downloading: isUpNext ? PolarColors.pillInk : accent
                    case .paused: isUpNext ? PolarColors.pillInk.opacity(0.75) : PolarColors.inkSecondary
                    case .failed: PolarColors.warning
                    }
                    Image(systemName: badgeIcon)
                        .font(.polar(8.5, weight: .bold, relativeTo: .caption2))
                        .foregroundStyle(badgeTint)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                        .padding(.trailing, 3.5)
                        .padding(.bottom, state.inProgress ? 7 : 3.5)
                        .allowsHitTesting(false)
                }
                if state.inProgress {
                    let clamped = min(max(state.fraction, 0.08), 1.0)
                    VStack {
                        Spacer(minLength: 0)
                        Capsule()
                            .fill(isUpNext ? PolarColors.pillInk : accent)
                            .scaleEffect(x: clamped, y: 1, anchor: .leading)
                            .frame(height: 2.5)
                            .padding(.horizontal, 5)
                            .padding(.bottom, 3.75)
                    }
                    .allowsHitTesting(false)
                }
            }
            .frame(height: 46)
            .opacity(state.unreleased ? 0.5 : 1)
        }
        .buttonStyle(PosterPressStyle())
        .disabled(state.unreleased)
        .hoverEffect(.highlight)
        .contextMenu {
            episodeContextMenuItems(
                episode: ep,
                displayNumber: num,
                state: state,
                model: model,
                onPlay: onPlay,
                onChooseSource: onChooseSource,
                onDownload: onDownload,
                onToggleWatched: onToggleWatched,
                markUpToAction: markUpToAction
            )
        } preview: {
            EpisodeTilePreview(
                episode: ep,
                fallbackArt: cardBackground,
                displayNumber: num,
                showSeasonPrefix: showSeasonPrefix,
                state: state,
                rating: ratings["\(ep.season):\(ep.episode)"],
                filler: filler,
                recap: recap
            )
        }
        .accessibilityLabel(
            [
                showSeasonPrefix
                    ? "\(L10n.Media.seasonNumber(season: Int(ep.season))), \(L10n.Media.episodeNumber(episode: Int(ep.episode)))"
                    : L10n.Media.episodeNumber(episode: Int(num)),
                ep.title,
                filler ? L10n.Anime.filler : "",
                recap ? L10n.Anime.recap : "",
                offline?.state == .done ? PolarL10n.string("apple_detail.downloaded", defaultValue: "Downloaded") : "",
                state.watched ? PolarL10n.string("apple_detail.watched", defaultValue: "Watched") : "",
                state.unreleased ? L10n.Anime.upcoming : "",
            ]
                .filter { !$0.isEmpty }.joined(separator: ", ")
        )
    }

    private func legend(upNext: Bool, watched: Bool, filler: Int, recap: Int, upcoming: Bool) -> some View {
        let keys: [(String, String, Color, Bool, Bool)] = [
            ("upNext", L10n.Player.upNext, PolarColors.pillLight, upNext, false),
            ("watched", PolarL10n.string("apple_detail.watched", defaultValue: "Watched"), PolarColors.fill1, watched, true),
            (
                "filler",
                PolarL10n.format("apple_detail.fillerCountLabel", defaultValue: "Filler (%1$@)", PolarL10n.shared.formatNumber(filler)),
                EpisodeFlagColors.filler,
                filler > 0,
                false
            ),
            (
                "recap",
                PolarL10n.format("apple_detail.recapCountLabel", defaultValue: "Recap (%1$@)", PolarL10n.shared.formatNumber(recap)),
                EpisodeFlagColors.recap,
                recap > 0,
                false
            ),
            ("upcoming", L10n.Anime.upcoming, PolarColors.inkTertiary, upcoming, false),
        ]
        return ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 12) {
                ForEach(keys.filter(\.3), id: \.0) { _, label, color, _, bordered in
                    HStack(spacing: 5) {
                        RoundedRectangle(cornerRadius: 2.5)
                            .fill(color)
                            .overlay(
                                RoundedRectangle(cornerRadius: 2.5)
                                    .strokeBorder(bordered ? PolarColors.hairlineStrong : .clear, lineWidth: 0.75)
                            )
                            .frame(width: 10, height: 10)
                        Text(label)
                            .font(.polar(11, weight: .medium, relativeTo: .caption2).monospacedDigit())
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                }
            }
        }
        .polarImmediateScrollTouches()
        .accessibilityHidden(true)
    }
}

/// What a long press on a grid tile shows: the episode's still, name and story.
private struct EpisodeTilePreview: View {
    let episode: Episode
    var fallbackArt: String? = nil
    var displayNumber: UInt32? = nil
    var showSeasonPrefix: Bool = false
    let state: EpisodeState
    let rating: Double?
    let filler: Bool
    let recap: Bool
    @Environment(\.polarSpoilers) private var spoilers

    var body: some View {
        let hidden = !state.watched
        let blurPreview = spoilers.blurStills && hidden
        let num = displayNumber ?? episode.episode
        let headingPrefix = showSeasonPrefix ? "S\(episode.season):E\(episode.episode) · " : "\(num). "
        VStack(alignment: .leading, spacing: 8) {
            PolarImage(
                url: episode.thumbnail ?? fallbackArt,
                fallbackURL: episode.thumbnail != nil ? fallbackArt : nil,
                maxPixelSize: 640,
                spoilerBlur: blurPreview
            )
                .frame(width: 300, height: 169)
                .overlay {
                    if blurPreview {
                        Color.black.opacity(0.22)
                            .allowsHitTesting(false)
                    }
                }
                .clipped()
            VStack(alignment: .leading, spacing: 6) {
                Text("\(headingPrefix)\(episode.title.isEmpty ? L10n.Media.episodeNumber(episode: Int(num)) : episode.title)")
                    .polarText(.headline)
                    .monospacedDigit()
                    .foregroundStyle(PolarColors.ink)
                HStack(spacing: 6) {
                    if let d = state.releaseDate {
                        Text(EpisodeState.formatFullDate(d))
                            .font(.polar(12, weight: .medium, relativeTo: .caption).monospacedDigit())
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                    if let rating { EpisodeRatingTag(rating: rating) }
                    EpisodeBadges(filler: filler, recap: recap)
                }
                if let overview = episode.overview, !overview.isEmpty, !(spoilers.hideOverviews && hidden) {
                    Text(overview)
                        .font(.polar(12.5, weight: .regular, relativeTo: .footnote))
                        .lineSpacing(2)
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(5)
                }
            }
            .padding(.horizontal, 12)
            .padding(.bottom, 12)
        }
        .frame(width: 300)
        .background(PolarColors.surface)
    }
}
