import PolarKit
import SwiftUI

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

    static func parse(_ raw: String) -> Date? {
        lock.lock()
        defer { lock.unlock() }
        if let hit = parsedCache[raw] {
            return hit
        }
        let parsed: Date? = isoFractional.date(from: raw)
            ?? isoBasic.date(from: raw)
            ?? dayOnly.date(from: String(raw.prefix(10)))
        if parsedCache.count > 1024 {
            parsedCache.removeAll(keepingCapacity: true)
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

    init(_ ep: Episode, progress: Resume?) {
        let date = ep.released.flatMap(EpisodeDateCache.parse)
        releaseDate = date
        watchedAt = PolarWatched.threshold
        let now = Date()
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

    static let shortDate: DateFormatter = {
        let f = DateFormatter()
        f.setLocalizedDateFormatFromTemplate("MMM d")
        return f
    }()

    static let fullDate: DateFormatter = {
        let f = DateFormatter()
        f.setLocalizedDateFormatFromTemplate("d MMM yyyy")
        return f
    }()
}

/// The episode-rating colour scale (`--rating-*` in tokens.css, steps in lib/library/episodeRatings.ts).
enum RatingScale {
    static let steps: [(min: Double, label: String, color: Color)] = [
        (0, "Bad", Color(hex: 0x6C3FA3)),
        (5, "Poor", Color(hex: 0xD9443A)),
        (6, "Mixed", Color(hex: 0xF0961C)),
        (7, "Good", Color(hex: 0xF2CF3C)),
        (8, "Great", Color(hex: 0x2BB05B)),
        (9, "Excellent", Color(hex: 0x18703F)),
        (9.7, "Masterpiece", Color(hex: 0x1E9BF0)),
    ]

    static func step(_ rating: Double) -> Int {
        var at = 0
        for (i, s) in steps.enumerated() where rating >= s.min { at = i }
        return at
    }

    static func fill(_ rating: Double) -> Color { steps[step(rating)].color }

    /// Mixed and Good are light fills: dark text on them.
    static func ink(_ rating: Double) -> Color {
        let s = step(rating)
        return s == 2 || s == 3 ? Color(white: 0.09) : .white
    }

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
    let label: String
    let episodes: [Episode]
    var isSpecials: Bool { id == 0 }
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
            let label = firstNum == lastNum ? "Episode \(firstNum)" : "Episodes \(firstNum)–\(lastNum)"
            groups.append(EpisodeChunkGroup(id: chunkIndex, label: label, episodes: slice))
            start = end
            chunkIndex += 1
        }

        if !specials.isEmpty {
            for ep in specials {
                groupOf[ep.id] = 0
            }
            groups.append(EpisodeChunkGroup(id: 0, label: "Specials", episodes: specials))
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

/// Adaptive surface/ink palette for the title sheet body so it renders cleanly in both dark and light modes.
private struct EpisodePalette {
    let scheme: ColorScheme
    var isLight: Bool { scheme == .light }
    var ink: Color { isLight ? Color(white: 0.09) : .white }
    var inkSecondary: Color { isLight ? Color.black.opacity(0.62) : Color.white.opacity(0.62) }
    var inkTertiary: Color { isLight ? Color.black.opacity(0.42) : Color.white.opacity(0.45) }
    var chipFill: Color { isLight ? Color.black.opacity(0.07) : Color.white.opacity(0.10) }
    var chipFillActive: Color { isLight ? Color.black.opacity(0.16) : Color.white.opacity(0.24) }
    var tileFill: Color { isLight ? Color.black.opacity(0.08) : Color.white.opacity(0.12) }
    var tileWatchedFill: Color { isLight ? Color.black.opacity(0.04) : Color.white.opacity(0.06) }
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

    @State private var searching = false
    @State private var query = ""
    @FocusState private var searchFocused: Bool
    @AppStorage("polarity.prefs.animeHideRecaps") private var hideRecaps = false
    @AppStorage("polarity.prefs.animeSkipFiller") private var skipFillerPref = false
    @State private var hideFiller = false
    @State private var initializedFillerPref = false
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
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme

    private enum SeasonWatchedAction {
        case markWatched
        case markUnwatched
    }

    /// Episodes a range shows at a time; a long season (One Piece) picks its range.
    private static let pageSize = 100

    private var palette: EpisodePalette { EpisodePalette(scheme: colorScheme) }
    private var showRatings: Bool { model.settings.ratingsEnabled }

    private var allowGrid: Bool { isAnime || basePool.count > 40 }

    private var layout: EpisodeLayoutChoice {
        // Settings → Browsing → Episode Layout, which the switch here also sets.
        let chosen = EpisodeLayoutChoice(rawValue: model.settings.episodeLayout) ?? .row
        return chosen == .grid && !allowGrid ? .row : chosen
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

    private var chunkLayout: (groups: [EpisodeChunkGroup], absoluteNumbers: [String: UInt32], groupOf: [String: Int]) {
        AnimeContinuousOrder.chunkGroups(episodes: allSourceEpisodes, chunkSize: Self.pageSize)
    }

    private var activeChunk: EpisodeChunkGroup? {
        let layout = chunkLayout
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

    /// Continuous 1…N numbering across regular seasons (`season > 0`) sorted by `(season, episode)`.
    private var absoluteNumbers: [String: UInt32] {
        chunkLayout.absoluteNumbers
    }

    private func flagKey(for ep: Episode) -> UInt32 {
        useAbsoluteFlags ? (absoluteNumbers[ep.id] ?? ep.episode) : ep.episode
    }

    private func isFiller(_ ep: Episode) -> Bool {
        EpisodeFlagLookup.isFiller(
            episode: ep,
            flagNumber: flagKey(for: ep),
            absoluteFlags: flags,
            flagsBySeason: flagsBySeason,
            useAbsoluteFlags: useAbsoluteFlags
        )
    }

    private func isRecap(_ ep: Episode) -> Bool {
        EpisodeFlagLookup.isRecap(
            episode: ep,
            flagNumber: flagKey(for: ep),
            absoluteFlags: flags,
            flagsBySeason: flagsBySeason,
            useAbsoluteFlags: useAbsoluteFlags
        )
    }

    private var hasFillerInPool: Bool {
        basePool.contains(where: isFiller)
    }

    private var hasRecapInPool: Bool {
        basePool.contains(where: isRecap)
    }

    private var visibleRegularSeasons: [UInt32] {
        var seen = Set<UInt32>()
        var out: [UInt32] = []
        for ep in basePool where ep.season > 0 && seen.insert(ep.season).inserted {
            out.append(ep.season)
        }
        return out
    }

    /// Base episode pool: active TMDB custom order group, continuous chunk, continuous Absolute, or selected Aired season.
    private var basePool: [Episode] {
        if let activeOrderResult, !activeOrderResult.groups.isEmpty {
            let safeIdx = min(max(0, selectedOrderGroupIdx), activeOrderResult.groups.count - 1)
            let byId = Dictionary(allSourceEpisodes.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            let mapped = activeOrderResult.groups[safeIdx].episodes.compactMap { byId[$0] }
            return mapped.isEmpty ? episodes : mapped
        }
        if isContinuousChunkMode {
            return activeChunk?.episodes ?? episodes
        }
        if order == .absolute {
            let regular = allSourceEpisodes
                .filter { $0.season > 0 }
                .sorted { ($0.season, $0.episode) < ($1.season, $1.episode) }
            return regular.isEmpty ? episodes : regular
        }
        return episodes
    }

    private var statesById: [String: EpisodeState] {
        Dictionary(basePool.map { ($0.id, EpisodeState($0, progress: progress[$0.id])) }, uniquingKeysWith: { first, _ in first })
    }

    private var watchedInPool: Int {
        basePool.filter { statesById[$0.id]?.watched == true }.count
    }

    private var shelf: [Episode] {
        var list = basePool
        if hideRecaps {
            list = list.filter { !isRecap($0) }
        }
        if hideFiller {
            list = list.filter { !isFiller($0) }
        }
        if hideWatched {
            list = list.filter { statesById[$0.id]?.watched != true }
        }
        if reversed {
            list.reverse()
        }
        return list
    }

    private var pages: Int { max(1, Int(ceil(Double(shelf.count) / Double(Self.pageSize)))) }

    private var currentPage: Int {
        if let page { return min(page, pages - 1) }
        let at = shelf.firstIndex { $0.id == upNextId } ?? 0
        return min(pages - 1, at / Self.pageSize)
    }

    /// Episodes the search finds across the show: by number, S×E code, absolute number, name, or story.
    private var found: [Episode] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        guard !q.isEmpty else { return [] }
        let compactQ = q.replacingOccurrences(of: " ", with: "").replacingOccurrences(of: ":", with: "")
        let pool = allEpisodes.isEmpty ? episodes : allEpisodes
        let absMap = absoluteNumbers
        return pool.filter { ep in
            String(ep.episode) == q
                || absMap[ep.id].map(String.init) == q
                || "s\(ep.season)e\(ep.episode)" == compactQ
                || "\(ep.season)x\(ep.episode)" == compactQ
                || ep.title.lowercased().contains(q)
                || (ep.overview?.lowercased().contains(q) ?? false)
        }
    }

    private var isSearchActive: Bool {
        searching && !query.trimmingCharacters(in: .whitespaces).isEmpty
    }

    private var visible: [Episode] {
        if isSearchActive { return found }
        guard pages > 1 else { return shelf }
        let start = currentPage * Self.pageSize
        return Array(shelf[start..<min(shelf.count, start + Self.pageSize)])
    }

    private func displayNumber(for ep: Episode) -> UInt32 {
        isContinuousNumbering ? (absoluteNumbers[ep.id] ?? ep.episode) : ep.episode
    }

    private func rangeLabel(_ i: Int) -> String {
        let start = i * Self.pageSize
        let end = min(shelf.count, start + Self.pageSize) - 1
        guard start < shelf.count, end >= start else { return "" }
        let firstNum = displayNumber(for: shelf[start])
        let lastNum = displayNumber(for: shelf[end])
        return "Episodes \(firstNum)–\(lastNum)"
    }

    private var totalEpisodeCount: Int {
        allEpisodes.isEmpty ? episodes.count : allEpisodes.count
    }

    private var hasActiveEpisodeControls: Bool {
        activeOrderResult != nil
            || forceAiredSeasons
            || (!isContinuousAnime && order == .absolute)
            || reversed
            || hideWatched
            || hideFiller
            || hideRecaps
            || model.settings.hideEpisodeThumbs
            || model.settings.hideEpisodeDescriptions
    }

    private var allReleasedInSeason: [Episode] {
        basePool.filter { !EpisodeState($0, progress: progress[$0.id]).unreleased }
    }

    private var seasonFullyWatched: Bool {
        let released = allReleasedInSeason
        return !released.isEmpty && released.allSatisfy { statesById[$0.id]?.watched == true }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            headerRow
                .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: searching)

            if pages > 1 && !isSearchActive && !isContinuousChunkMode {
                episodeRangePicker
            }

            if isSearchActive && visible.isEmpty {
                VStack(spacing: 8) {
                    Text("No episodes match “\(query)”.")
                        .font(.polar(.subheadline))
                        .foregroundStyle(palette.inkTertiary)
                    Button("Clear Search") {
                        query = ""
                    }
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 20)
            } else if visible.isEmpty {
                VStack(spacing: 8) {
                    Text(hideWatched || hideFiller || hideRecaps ? "No episodes match these filters." : "No episodes to play yet.")
                        .font(.polar(.subheadline))
                        .foregroundStyle(palette.inkTertiary)
                    if hideWatched || hideFiller || hideRecaps {
                        Button("Reset Episode Filters") {
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) {
                                hideWatched = false
                                hideFiller = false
                                hideRecaps = false
                            }
                        }
                        .font(.polar(.caption, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 20)
            } else {
                ZStack(alignment: .topLeading) {
                    episodesBody
                        .id("\(selectedSeason):\(activeChunk?.id ?? 0):\(forceAiredSeasons):\(order.rawValue):\(currentPage):\(layout.rawValue):\(isSearchActive)")
                        .transition(.polarSwap(from: swapEdge, reduced: reduceMotion))
                }
                .frame(maxWidth: .infinity, alignment: .topLeading)
            }
        }
        .onAppear {
            if !initializedFillerPref {
                initializedFillerPref = true
                if isAnime && skipFillerPref {
                    hideFiller = true
                }
            }
        }
        .onChange(of: skipFillerPref) { _, skip in
            if isAnime {
                hideFiller = skip
            }
        }
        .onChange(of: selectedSeason) { _, _ in page = nil }
        .onChange(of: order) { _, _ in page = nil }
        .onChange(of: activeOrderResult?.id) { _, _ in
            selectedOrderGroupIdx = 0
            page = nil
        }
        .sensoryFeedback(.selection, trigger: selectedSeason)
        .confirmationDialog(
            confirmingSeasonAction == .markWatched ? "Mark \(seasonLabel) as Watched?" : "Mark \(seasonLabel) as Unwatched?",
            isPresented: Binding(
                get: { confirmingSeasonAction != nil },
                set: { if !$0 { confirmingSeasonAction = nil } }
            ),
            titleVisibility: .visible
        ) {
            if confirmingSeasonAction == .markWatched {
                Button("Mark \(allReleasedInSeason.count) Episodes Watched") {
                    onMarkSeasonWatched?(allReleasedInSeason)
                }
            } else {
                Button("Clear Watch Progress", role: .destructive) {
                    onMarkSeasonUnwatched?(basePool)
                }
            }
            Button("Cancel", role: .cancel) {}
        }
    }

    private var seasonLabel: String {
        if let activeOrderResult, !activeOrderResult.groups.isEmpty {
            let safeIdx = min(max(0, selectedOrderGroupIdx), activeOrderResult.groups.count - 1)
            return activeOrderResult.groups[safeIdx].name
        }
        if isContinuousChunkMode {
            return activeChunk?.label ?? "Episodes"
        }
        if order == .absolute { return "All Episodes" }
        return selectedSeason == 0 ? "Specials" : "Season \(selectedSeason)"
    }

    private var episodeRangePicker: some View {
        Menu {
            ForEach(0..<pages, id: \.self) { i in
                Button {
                    swapEdge = i >= currentPage ? .trailing : .leading
                    withAnimation(reduceMotion ? nil : PolarMotion.snappy) { page = i }
                } label: {
                    if i == currentPage {
                        Label(rangeLabel(i), systemImage: "checkmark")
                    } else {
                        Text(rangeLabel(i))
                    }
                }
            }
        } label: {
            HStack(spacing: 6) {
                Text(rangeLabel(currentPage))
                Image(systemName: "chevron.down")
                    .font(.polar(10, weight: .bold))
            }
            .font(.polar(13, weight: .semibold))
            .foregroundStyle(palette.ink)
            .padding(.horizontal, 12)
            .frame(height: 36)
            .background(palette.chipFill, in: Capsule())
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
    }

    private var episodesOptionsMenu: some View {
        let layoutOptions: [EpisodeLayoutChoice] = allowGrid ? [.row, .list, .grid] : [.row, .list]
        return Menu {
            Menu {
                ForEach(layoutOptions, id: \.self) { choice in
                    Button {
                        guard model.settings.episodeLayout != choice.rawValue else { return }
                        var next = model.settings
                        next.episodeLayout = choice.rawValue
                        swapEdge = PolarMotion.edge(from: layout, to: choice, in: layoutOptions)
                        withAnimation(reduceMotion ? nil : PolarMotion.snappy) { model.saveSettings(next) }
                    } label: {
                        let title = choice == .row ? "Row" : choice == .list ? "List" : "Grid"
                        if layout == choice {
                            Label(title, systemImage: "checkmark")
                        } else {
                            Text(title)
                        }
                    }
                }
            } label: {
                Label("Layout", systemImage: "square.grid.2x2")
            }

            if isContinuousAnime || seasons.count > 1 || !episodeOrderOptions.isEmpty {
                Menu {
                    if isContinuousAnime {
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) {
                                forceAiredSeasons = false
                                order = .aired
                            }
                            onSelectEpisodeOrder?(nil)
                        } label: {
                            if activeOrderResult == nil && !forceAiredSeasons {
                                Label("Continuous Episodes (Default)", systemImage: "checkmark")
                            } else {
                                Text("Continuous Episodes (Default)")
                            }
                        }

                        if seasons.count > 1 {
                            Button {
                                withAnimation(reduceMotion ? nil : PolarMotion.snappy) {
                                    forceAiredSeasons = true
                                    order = .aired
                                }
                                onSelectEpisodeOrder?(nil)
                            } label: {
                                if activeOrderResult == nil && forceAiredSeasons {
                                    Label("IMDb Seasons (Aired)", systemImage: "checkmark")
                                } else {
                                    Text("IMDb Seasons (Aired)")
                                }
                            }
                        }
                    } else {
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) { order = .aired }
                            onSelectEpisodeOrder?(nil)
                        } label: {
                            if activeOrderResult == nil && order == .aired {
                                Label("Aired Order", systemImage: "checkmark")
                            } else {
                                Text("Aired Order")
                            }
                        }

                        if seasons.count > 1 {
                            Button {
                                onSelectEpisodeOrder?(nil)
                                withAnimation(reduceMotion ? nil : PolarMotion.snappy) { order = .absolute }
                            } label: {
                                if activeOrderResult == nil && order == .absolute {
                                    Label("Continuous Numbering", systemImage: "checkmark")
                                } else {
                                    Text("Continuous Numbering")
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
                    Label("Episode Order", systemImage: "list.number")
                }
            }

            Menu {
                Button {
                    withAnimation(reduceMotion ? nil : PolarMotion.snappy) { reversed = false }
                } label: {
                    if !reversed {
                        Label("Oldest First", systemImage: "checkmark")
                    } else {
                        Text("Oldest First")
                    }
                }
                Button {
                    withAnimation(reduceMotion ? nil : PolarMotion.snappy) { reversed = true }
                } label: {
                    if reversed {
                        Label("Newest First", systemImage: "checkmark")
                    } else {
                        Text("Newest First")
                    }
                }
            } label: {
                Label("Sort", systemImage: "arrow.up.arrow.down")
            }

            if watchedInPool > 0 || hasFillerInPool || hasRecapInPool {
                Menu {
                    if watchedInPool > 0 {
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) { hideWatched.toggle() }
                        } label: {
                            if hideWatched {
                                Label("Hide Watched (\(watchedInPool))", systemImage: "checkmark")
                            } else {
                                Text("Hide Watched (\(watchedInPool))")
                            }
                        }
                    }
                    if hasFillerInPool {
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) { hideFiller.toggle() }
                        } label: {
                            if hideFiller {
                                Label("Hide Filler", systemImage: "checkmark")
                            } else {
                                Text("Hide Filler")
                            }
                        }
                    }
                    if hasRecapInPool {
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) { hideRecaps.toggle() }
                        } label: {
                            if hideRecaps {
                                Label("Hide Recaps", systemImage: "checkmark")
                            } else {
                                Text("Hide Recaps")
                            }
                        }
                    }
                } label: {
                    Label("Filters", systemImage: "line.3.horizontal.decrease.circle")
                }
            }

            Menu {
                Button {
                    var next = model.settings
                    next.hideEpisodeThumbs.toggle()
                    model.saveSettings(next)
                } label: {
                    if model.settings.hideEpisodeThumbs {
                        Label("Blur Unwatched Stills", systemImage: "checkmark")
                    } else {
                        Text("Blur Unwatched Stills")
                    }
                }
                Button {
                    var next = model.settings
                    next.hideEpisodeDescriptions.toggle()
                    model.saveSettings(next)
                } label: {
                    if model.settings.hideEpisodeDescriptions {
                        Label("Hide Unwatched Descriptions", systemImage: "checkmark")
                    } else {
                        Text("Hide Unwatched Descriptions")
                    }
                }
            } label: {
                Label("Spoilers", systemImage: "eye.slash")
            }

            if onShowRatings != nil || (onMarkSeasonWatched != nil && !allReleasedInSeason.isEmpty && !seasonFullyWatched) || (onMarkSeasonUnwatched != nil && watchedInPool > 0) {
                Divider()
            }

            if let onShowRatings {
                Button(action: onShowRatings) {
                    Label("Episode Ratings", systemImage: "chart.bar.fill")
                }
            }

            if onMarkSeasonWatched != nil, !allReleasedInSeason.isEmpty, !seasonFullyWatched {
                Button {
                    if allReleasedInSeason.count > 5 {
                        confirmingSeasonAction = .markWatched
                    } else {
                        onMarkSeasonWatched?(allReleasedInSeason)
                    }
                } label: {
                    Label("Mark \(seasonLabel) Watched", systemImage: "checkmark.circle")
                }
            }

            if onMarkSeasonUnwatched != nil, watchedInPool > 0 {
                Button(role: .destructive) {
                    confirmingSeasonAction = .markUnwatched
                } label: {
                    Label("Mark \(seasonLabel) Unwatched", systemImage: "arrow.uturn.backward")
                }
            }
        } label: {
            Image(systemName: hasActiveEpisodeControls ? "ellipsis.circle.fill" : "ellipsis.circle")
                .font(.polar(20, weight: .medium))
                .foregroundStyle(palette.ink.opacity(hasActiveEpisodeControls ? 1.0 : 0.78))
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel("Episode options")
    }

    @ViewBuilder
    private var episodesBody: some View {
        let effectiveRatings = showRatings ? ratings : [:]
        let activeDisplayNumbers: [String: UInt32]? = isContinuousNumbering ? absoluteNumbers : nil
        let activeFlagNumbers: [String: UInt32]? = useAbsoluteFlags ? absoluteNumbers : nil
        let showPrefix = isSearchActive && !isContinuousNumbering
        switch layout {
        case .row:
            EpisodeStrip(
                card: card,
                episodes: visible,
                displayNumbers: activeDisplayNumbers,
                flagNumbers: activeFlagNumbers,
                showSeasonPrefix: showPrefix,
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
                onToggleWatched: onToggleWatched
            )
            .id("\(selectedSeason):\(activeChunk?.id ?? 0):\(forceAiredSeasons):\(order.rawValue):\(currentPage)")
        case .list:
            LazyVStack(alignment: .leading, spacing: 18) {
                ForEach(visible, id: \.id) { ep in
                    EpisodeListRow(
                        card: card,
                        episode: ep,
                        displayNumber: displayNumber(for: ep),
                        flagNumber: flagKey(for: ep),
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
                        onToggleWatched: onToggleWatched
                    )
                }
            }
        case .grid:
            let activeChunkIsSpecials = activeChunk?.isSpecials ?? false
            let regularAll = allSourceEpisodes.filter { $0.season > 0 }
            let gridTotal = (isContinuousChunkMode && !activeChunkIsSpecials) ? regularAll.count : basePool.count
            let gridWatched = (isContinuousChunkMode && !activeChunkIsSpecials)
                ? regularAll.filter { EpisodeState($0, progress: progress[$0.id]).watched }.count
                : watchedInPool
            EpisodeNumberGrid(
                episodes: visible,
                displayNumbers: activeDisplayNumbers,
                flagNumbers: activeFlagNumbers,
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
                onToggleWatched: onToggleWatched
            )
        }
        Color.clear
            .frame(height: 0)
            .task(id: "\(useAbsoluteFlags)|\(visibleRegularSeasons.map(String.init).joined(separator: ","))") {
                guard !useAbsoluteFlags, visibleRegularSeasons.count > 1 else { return }
                onEnsureSeasonFlags?(visibleRegularSeasons)
            }
    }

    @ViewBuilder
    private var seasonChooser: some View {
        let name: (UInt32) -> String = { $0 == 0 ? "Specials" : "Season \($0)" }
        if let activeOrderResult, !activeOrderResult.groups.isEmpty {
            let safeIdx = min(max(0, selectedOrderGroupIdx), activeOrderResult.groups.count - 1)
            if activeOrderResult.groups.count > 1 {
                Menu {
                    ForEach(Array(activeOrderResult.groups.enumerated()), id: \.offset) { idx, group in
                        Button {
                            guard idx != safeIdx else { return }
                            swapEdge = idx > safeIdx ? .trailing : .leading
                            withAnimation(PolarMotion.snappy) {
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
                    HStack(spacing: 7) {
                        Text(activeOrderResult.groups[safeIdx].name)
                            .font(.polar(16, weight: .semibold))
                            .lineLimit(1)
                        Image(systemName: "chevron.down")
                            .font(.polar(12, weight: .bold))
                    }
                    .foregroundStyle(palette.ink)
                    .padding(.horizontal, 16)
                    .frame(height: 40)
                    .background(palette.chipFill, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
            } else {
                Text(activeOrderResult.groups[0].name)
                    .font(.polar(16, weight: .semibold))
                    .foregroundStyle(palette.ink.opacity(0.9))
            }
        } else if isContinuousChunkMode {
            let groups = chunkLayout.groups
            let current = activeChunk ?? groups.first
            if groups.count > 1, let current {
                Menu {
                    ForEach(groups) { group in
                        Button {
                            guard group.id != current.id else { return }
                            let curIdx = groups.firstIndex(where: { $0.id == current.id }) ?? 0
                            let nextIdx = groups.firstIndex(where: { $0.id == group.id }) ?? 0
                            swapEdge = nextIdx > curIdx ? .trailing : .leading
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) {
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
                    HStack(spacing: 7) {
                        Text(current.label)
                            .font(.polar(16, weight: .semibold))
                            .lineLimit(1)
                        Image(systemName: "chevron.down")
                            .font(.polar(12, weight: .bold))
                    }
                    .foregroundStyle(palette.ink)
                    .padding(.horizontal, 16)
                    .frame(height: 40)
                    .background(palette.chipFill, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
            } else {
                Text(current?.label ?? "Episodes")
                    .font(.polar(16, weight: .semibold))
                    .foregroundStyle(palette.ink.opacity(0.9))
            }
        } else if order == .absolute {
            Button {
                withAnimation(PolarMotion.snappy) { order = .aired }
            } label: {
                HStack(spacing: 6) {
                    Text("All Episodes")
                        .font(.polar(16, weight: .semibold))
                    Image(systemName: "xmark.circle.fill")
                        .font(.polar(13))
                        .opacity(0.6)
                }
                .foregroundStyle(palette.ink)
                .padding(.horizontal, 14)
                .frame(height: 40)
                .background(palette.chipFillActive, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("All Episodes, switch back to seasons")
        } else if seasons.count > 1 {
            Menu {
                ForEach(seasons, id: \.self) { season in
                    Button {
                        guard season != selectedSeason else { return }
                        swapEdge = season > selectedSeason ? .trailing : .leading
                        withAnimation(PolarMotion.snappy) { selectedSeason = season }
                    } label: {
                        if season == selectedSeason {
                            Label(name(season), systemImage: "checkmark")
                        } else {
                            Text(name(season))
                        }
                    }
                }
            } label: {
                HStack(spacing: 7) {
                    Text(name(selectedSeason))
                        .font(.polar(16, weight: .semibold))
                    Image(systemName: "chevron.down")
                        .font(.polar(12, weight: .bold))
                }
                .foregroundStyle(palette.ink)
                .padding(.horizontal, 16)
                .frame(height: 40)
                .background(palette.chipFill, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        } else {
            Text(seasons.first.map(name) ?? "Episodes")
                .font(.polar(16, weight: .semibold))
                .foregroundStyle(palette.ink.opacity(0.9))
        }
    }

    private var headerRow: some View {
        HStack(spacing: 6) {
            if searching {
                searchField
                    .transition(.opacity)
            } else {
                seasonChooser
                    .fixedSize()
                    .transition(.opacity)
            }
            Spacer(minLength: 8)
            HStack(spacing: 0) {
                if totalEpisodeCount > 12 || searching {
                    Button {
                        withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.2)) {
                            searching.toggle()
                            if !searching { query = "" }
                        }
                        searchFocused = searching
                    } label: {
                        Image(systemName: searching ? "xmark" : "magnifyingglass")
                            .font(.polar(16, weight: .semibold))
                            .foregroundStyle(palette.ink.opacity(searching ? 1 : 0.78))
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                            .contentTransition(.symbolEffect(.replace))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(searching ? "Close episode search" : "Search episodes")
                }

                episodesOptionsMenu
            }
            .fixedSize()
        }
    }

    private var searchField: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").font(.polar(13, weight: .semibold)).foregroundStyle(palette.inkTertiary)
            TextField("Search episodes", text: $query)
                .textFieldStyle(.plain)
                .font(.polar(15))
                .foregroundStyle(palette.ink)
                .focused($searchFocused)
                .submitLabel(.search)
                .autocorrectionDisabled()
            if !query.isEmpty {
                Button {
                    query = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.polar(14))
                        .foregroundStyle(palette.inkTertiary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
            }
        }
        .padding(.horizontal, 12)
        .frame(height: 40)
        .background(palette.chipFill, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}

/// Interactive download button for an episode row/card: starts download, pauses/resumes active downloads,
/// or plays/deletes completed offline files with confirmation.
struct EpisodeDownloadButton: View {
    let episode: Episode
    @Bindable var model: AppModel
    var iconSize: CGFloat = 18
    var ink: Color = .white
    var onDownload: ((Episode) -> Void)?
    var onPlay: ((Episode) -> Void)?

    @State private var confirmingDelete = false

    private var offline: OfflineDownload? {
        model.downloadForVideo(episode.id)
    }

    var body: some View {
        Group {
            if let offline {
                switch offline.state {
                case .downloading:
                    Button {
                        model.pauseDownload(id: offline.id)
                    } label: {
                        ZStack {
                            Circle()
                                .stroke(ink.opacity(0.22), lineWidth: 2)
                            Circle()
                                .trim(from: 0, to: max(0.05, offline.progressFraction))
                                .stroke(model.settings.resolvedAccentColor, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                                .rotationEffect(.degrees(-90))
                            Image(systemName: "pause.fill")
                                .font(.system(size: 8, weight: .bold))
                                .foregroundStyle(ink)
                        }
                        .frame(width: 22, height: 22)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Pause download, \(Int(offline.progressFraction * 100)) percent")

                case .paused:
                    Button {
                        model.resumeDownload(id: offline.id)
                    } label: {
                        Image(systemName: "arrow.clockwise.circle")
                            .font(.polar(iconSize, weight: .medium))
                            .foregroundStyle(ink)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Resume download")

                case .done:
                    Menu {
                        if let onPlay {
                            Button {
                                onPlay(episode)
                            } label: {
                                Label("Play Offline", systemImage: "play.fill")
                            }
                        }
                        Button(role: .destructive) {
                            confirmingDelete = true
                        } label: {
                            Label("Delete Download", systemImage: "trash")
                        }
                    } label: {
                        Image(systemName: "arrow.down.circle.fill")
                            .font(.polar(iconSize, weight: .medium))
                            .foregroundStyle(Color.green)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .accessibilityLabel("Downloaded, manage offline copy")

                case .failed:
                    Button {
                        model.deleteDownload(id: offline.id)
                        onDownload?(episode)
                    } label: {
                        Image(systemName: "exclamationmark.arrow.circlepath")
                            .font(.polar(iconSize, weight: .medium))
                            .foregroundStyle(Color.orange)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Retry failed download")
                }
            } else {
                Button {
                    onDownload?(episode)
                } label: {
                    Image(systemName: "arrow.down.to.line")
                        .font(.polar(iconSize, weight: .medium))
                        .foregroundStyle(ink.opacity(0.78))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Download episode \(episode.episode)")
            }
        }
        .confirmationDialog("Delete Offline Episode?", isPresented: $confirmingDelete, titleVisibility: .visible) {
            Button("Delete Download", role: .destructive) {
                model.deleteDownload(id: episode.id)
            }
            Button("Cancel", role: .cancel) {}
        }
    }
}

/// Shared episode context menu across Row, List, and Grid layouts.
@MainActor
@ViewBuilder
private func episodeContextMenuItems(
    episode: Episode,
    state: EpisodeState,
    model: AppModel,
    onPlay: @escaping (Episode) -> Void,
    onChooseSource: ((Episode) -> Void)?,
    onDownload: ((Episode) -> Void)?,
    onToggleWatched: ((Episode, Bool) -> Void)?
) -> some View {
    let offline = model.downloadForVideo(episode.id)
    if !state.unreleased {
        Button {
            onPlay(episode)
        } label: {
            Label(
                offline?.state == .done ? "Play Offline" : (state.inProgress ? "Resume Episode \(episode.episode)" : "Play Episode \(episode.episode)"),
                systemImage: "play.fill"
            )
        }

        if let onChooseSource {
            Button {
                onChooseSource(episode)
            } label: {
                Label("Choose Source…", systemImage: "square.stack.3d.up")
            }
        }

        if let onToggleWatched {
            Button {
                onToggleWatched(episode, !state.watched)
            } label: {
                Label(
                    state.watched ? "Mark as Unwatched" : "Mark as Watched",
                    systemImage: state.watched ? "eye.slash" : "checkmark.circle"
                )
            }
        }

        if let offline {
            if offline.state == .downloading {
                Button {
                    model.pauseDownload(id: offline.id)
                } label: {
                    Label("Pause Download", systemImage: "pause.circle")
                }
            } else if offline.state == .paused {
                Button {
                    model.resumeDownload(id: offline.id)
                } label: {
                    Label("Resume Download", systemImage: "play.circle")
                }
            }
            Button(role: .destructive) {
                model.deleteDownload(id: offline.id)
            } label: {
                Label("Remove Download", systemImage: "trash")
            }
        } else if let onDownload {
            Button {
                onDownload(episode)
            } label: {
                Label("Download Episode", systemImage: "arrow.down.to.line")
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
            if filler { mark("Filler", color: Color(hex: 0xF0961C)) }
            if recap { mark("Recap", color: Color(hex: 0xF2CF3C)) }
        }
    }

    private func mark(_ text: String, color: Color) -> some View {
        Text(text.uppercased())
            .font(.polar(9, weight: .bold))
            .tracking(0.4)
            .foregroundStyle(color)
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .overlay(RoundedRectangle(cornerRadius: 3, style: .continuous).strokeBorder(color.opacity(0.7), lineWidth: 0.8))
    }
}

/// IMDb's rating for an episode: quiet monochrome pill by default, or color-coded when `ratingColors` is on.
struct EpisodeRatingTag: View {
    let rating: Double
    @Environment(\.polarCardStyle) private var cardStyle

    var body: some View {
        HStack(spacing: 3) {
            Image(systemName: "star.fill")
                .font(.polar(8, weight: .bold))
                .foregroundStyle(cardStyle.ratingColors ? RatingScale.ink(rating) : PolarColors.imdbGold)
            Text(RatingScale.format(rating))
                .font(.polar(11, weight: .bold).monospacedDigit())
                .foregroundStyle(cardStyle.ratingColors ? RatingScale.ink(rating) : PolarColors.ink)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 2.5)
        .background(
            cardStyle.ratingColors ? RatingScale.fill(rating) : PolarColors.fill2,
            in: RoundedRectangle(cornerRadius: 4, style: .continuous)
        )
        .accessibilityLabel("IMDb \(RatingScale.format(rating))")
    }
}

/// The still with its play ring, watched badge, up-next tag, and progress, shared by the list and the strip.
private struct EpisodeStill: View {
    let url: String?
    let fallback: String?
    let width: CGFloat
    let height: CGFloat
    let state: EpisodeState
    let ring: CGFloat
    var isUpNext: Bool = false
    var accent: Color
    @Environment(\.polarSpoilers) private var spoilers

    var body: some View {
        ZStack {
            PolarImage(url: url ?? fallback, maxPixelSize: Int(width * 2.4))
                .frame(width: width, height: height)
                .blur(radius: spoilers.blurStills && !state.watched ? 22 : 0)
                .brightness(spoilers.blurStills && !state.watched ? -0.3 : 0)
                .scaleEffect(spoilers.blurStills && !state.watched ? 1.15 : 1)
                .frame(width: width, height: height)
                .clipped()

            if state.unreleased {
                Text(state.releaseDate.map { EpisodeState.shortDate.string(from: $0) } ?? "Soon")
                    .font(.polar(12, weight: .bold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(.black.opacity(0.6), in: Capsule())
            } else {
                Circle()
                    .fill(Color.black.opacity(0.42))
                    .frame(width: ring, height: ring)
                    .overlay(
                        Image(systemName: "play.fill")
                            .font(.polar(ring * 0.38))
                            .foregroundStyle(.white)
                            .offset(x: ring * 0.04)
                    )
                    .overlay(Circle().strokeBorder(Color.white.opacity(0.85), lineWidth: 1.3))
            }

            if state.watched {
                Image(systemName: "checkmark.circle.fill")
                    .font(.system(size: 15, weight: .bold))
                    .foregroundStyle(.white, Color.green)
                    .shadow(color: .black.opacity(0.5), radius: 3, y: 1)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
                    .padding(6)
            } else if isUpNext && !state.unreleased {
                Text("UP NEXT")
                    .font(.polar(9, weight: .heavy))
                    .tracking(0.5)
                    .foregroundStyle(.black)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2.5)
                    .background(Color.white, in: Capsule())
                    .shadow(color: .black.opacity(0.4), radius: 3, y: 1)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .padding(6)
            }

            if state.fraction > 0 {
                VStack {
                    Spacer()
                    GeometryReader { geo in
                        ZStack(alignment: .leading) {
                            Rectangle().fill(Color.white.opacity(0.28))
                            Rectangle()
                                .fill(accent)
                                .frame(width: geo.size.width * max(state.fraction, 0.03))
                        }
                    }
                    .frame(height: 3)
                }
            }
        }
        .frame(width: width, height: height)
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
    }
}

func episodeMeta(_ ep: Episode, state: EpisodeState, progress: Resume?, runtime: String?) -> String {
    if state.unreleased {
        return state.releaseDate.map { "Coming \(EpisodeState.shortDate.string(from: $0))" } ?? "Not yet released"
    }
    if state.soon, let d = state.releaseDate {
        return "Airs \(EpisodeState.shortDate.string(from: d))"
    }
    if state.inProgress, let progress {
        let left = max(0, Int((progress.duration - progress.position) / 60))
        return "\(left)m left"
    }
    if state.watched {
        return runtime.map { "Watched · \($0)" } ?? "Watched"
    }
    return runtime ?? ""
}

struct EpisodeListRow: View {
    @Environment(\.polarSpoilers) private var spoilers
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.polarAccent) private var accent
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

    private var palette: EpisodePalette { EpisodePalette(scheme: colorScheme) }

    var body: some View {
        let ep = episode
        let state = EpisodeState(ep, progress: progress)
        let num = displayNumber ?? ep.episode
        let flagNum = flagNumber ?? ep.episode
        let prefix = showSeasonPrefix ? "S\(ep.season):E\(ep.episode) · " : "\(num). "
        let titleLabel = "\(prefix)\(ep.title.isEmpty ? "Episode \(num)" : ep.title)"

        VStack(alignment: .leading, spacing: 9) {
            HStack(spacing: 12) {
                Button {
                    onPlay(ep)
                } label: {
                    HStack(spacing: 12) {
                        EpisodeStill(
                            url: ep.thumbnail,
                            fallback: card.background,
                            width: 132,
                            height: 74,
                            state: state,
                            ring: 34,
                            isUpNext: isUpNext,
                            accent: accent
                        )

                        VStack(alignment: .leading, spacing: 4) {
                            Text(titleLabel)
                                .font(.polar(15, weight: .bold))
                                .foregroundStyle(palette.ink)
                                .lineLimit(2)
                                .multilineTextAlignment(.leading)
                            HStack(spacing: 6) {
                                let meta = episodeMeta(ep, state: state, progress: progress, runtime: runtime)
                                if !meta.isEmpty {
                                    Text(meta)
                                        .font(.polar(.caption))
                                        .foregroundStyle(palette.inkSecondary)
                                }
                                if let rating { EpisodeRatingTag(rating: rating) }
                                EpisodeBadges(
                                    filler: ep.season > 0 && flags.filler.contains(flagNum),
                                    recap: ep.season > 0 && flags.recap.contains(flagNum)
                                )
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(state.unreleased)
                .accessibilityLabel("Play \(titleLabel)")

                if !state.unreleased {
                    EpisodeDownloadButton(
                        episode: ep,
                        model: model,
                        iconSize: 19,
                        ink: palette.ink,
                        onDownload: onDownload,
                        onPlay: onPlay
                    )
                }
            }

            if let overview = ep.overview, !overview.isEmpty, !(spoilers.hideOverviews && !state.watched) {
                Text(overview)
                    .font(.polar(13))
                    .lineSpacing(2)
                    .foregroundStyle(palette.inkSecondary)
                    .lineLimit(3)
            }
        }
        .contentShape(Rectangle())
        .contextMenu {
            episodeContextMenuItems(
                episode: ep,
                state: state,
                model: model,
                onPlay: onPlay,
                onChooseSource: onChooseSource,
                onDownload: onDownload,
                onToggleWatched: onToggleWatched
            )
        }
    }
}

/// A season side by side (Polarity's own layout), opening on the episode you're up to.
struct EpisodeStrip: View {
    @Environment(\.polarSpoilers) private var spoilers
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.polarAccent) private var accent
    let card: Card
    let episodes: [Episode]
    var displayNumbers: [String: UInt32]? = nil
    var flagNumbers: [String: UInt32]? = nil
    var showSeasonPrefix: Bool = false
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

    private var palette: EpisodePalette { EpisodePalette(scheme: colorScheme) }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 12) {
                    ForEach(episodes, id: \.id) { ep in
                        episodeCard(ep).id(ep.id)
                    }
                }
                .scrollTargetLayout()
            }
            .scrollTargetBehavior(.viewAligned)
            .scrollDismissesKeyboard(.interactively)
            .onAppear {
                if let upNextId, episodes.contains(where: { $0.id == upNextId }) {
                    proxy.scrollTo(upNextId, anchor: .leading)
                }
            }
        }
    }

    private func episodeCard(_ ep: Episode) -> some View {
        let p = progress[ep.id]
        let state = EpisodeState(ep, progress: p)
        let rating = ratings["\(ep.season):\(ep.episode)"]
        let num = displayNumbers?[ep.id] ?? ep.episode
        let codeLabel = showSeasonPrefix ? "S\(ep.season)E\(ep.episode)" : "\(num)"
        let meta = [
            episodeMeta(ep, state: state, progress: p, runtime: runtime),
            !state.unreleased && !state.soon ? state.releaseDate.map { EpisodeState.fullDate.string(from: $0) } : nil,
        ].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")

        return VStack(alignment: .leading, spacing: 7) {
            Button {
                onPlay(ep)
            } label: {
                EpisodeStill(
                    url: ep.thumbnail,
                    fallback: card.background,
                    width: 230,
                    height: 129,
                    state: state,
                    ring: 40,
                    isUpNext: ep.id == upNextId,
                    accent: accent
                )
            }
            .buttonStyle(.plain)
            .disabled(state.unreleased)
            .accessibilityLabel("Play episode \(codeLabel), \(ep.title)")

            HStack(alignment: .center, spacing: 6) {
                Button {
                    onPlay(ep)
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(codeLabel)
                            .font(.polar(14, weight: .heavy).monospacedDigit())
                            .foregroundStyle(palette.inkTertiary)
                        Text(ep.title.isEmpty ? "Episode \(ep.episode)" : ep.title)
                            .font(.polar(15, weight: .bold))
                            .foregroundStyle(palette.ink)
                            .lineLimit(1)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(state.unreleased)

                if !state.unreleased {
                    EpisodeDownloadButton(
                        episode: ep,
                        model: model,
                        iconSize: 16,
                        ink: palette.ink,
                        onDownload: onDownload,
                        onPlay: onPlay
                    )
                }
            }

            HStack(spacing: 6) {
                if !meta.isEmpty {
                    Text(meta).font(.polar(.caption)).foregroundStyle(palette.inkSecondary).lineLimit(1)
                }
                if let rating { EpisodeRatingTag(rating: rating) }
                let flagNum = flagNumbers?[ep.id] ?? ep.episode
                EpisodeBadges(
                    filler: EpisodeFlagLookup.isFiller(
                        episode: ep,
                        flagNumber: flagNum,
                        absoluteFlags: flags,
                        flagsBySeason: flagsBySeason,
                        useAbsoluteFlags: useAbsoluteFlags
                    ),
                    recap: EpisodeFlagLookup.isRecap(
                        episode: ep,
                        flagNumber: flagNum,
                        absoluteFlags: flags,
                        flagsBySeason: flagsBySeason,
                        useAbsoluteFlags: useAbsoluteFlags
                    )
                )
            }
            if let overview = ep.overview, !overview.isEmpty, !(spoilers.hideOverviews && !state.watched) {
                Text(overview)
                    .font(.polar(13))
                    .foregroundStyle(palette.inkSecondary)
                    .lineLimit(3)
                    .multilineTextAlignment(.leading)
            }
        }
        .frame(width: 230, alignment: .leading)
        .contextMenu {
            episodeContextMenuItems(
                episode: ep,
                state: state,
                model: model,
                onPlay: onPlay,
                onChooseSource: onChooseSource,
                onDownload: onDownload,
                onToggleWatched: onToggleWatched
            )
        }
    }
}

/// The compact numbered grid for long runs (desk/EpisodeGrid.tsx): a tile per episode, coloured by where it
/// stands, with what's watched, the fillers and the order to hand. A long press previews the episode.
struct EpisodeNumberGrid: View {
    let episodes: [Episode]
    var displayNumbers: [String: UInt32]? = nil
    var flagNumbers: [String: UInt32]? = nil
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

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.polarAccent) private var accent
    private var palette: EpisodePalette { EpisodePalette(scheme: colorScheme) }

    var body: some View {
        let states = Dictionary(episodes.map { ($0.id, EpisodeState($0, progress: progress[$0.id])) }, uniquingKeysWith: { first, _ in first })
        let watched = watchedTotal ?? episodes.filter { states[$0.id]?.watched == true }.count
        let fillerCount = episodes.filter { ep in
            let flagNum = flagNumbers?[ep.id] ?? ep.episode
            return EpisodeFlagLookup.isFiller(
                episode: ep,
                flagNumber: flagNum,
                absoluteFlags: flags,
                flagsBySeason: flagsBySeason,
                useAbsoluteFlags: useAbsoluteFlags
            )
        }.count
        let recapCount = episodes.filter { ep in
            let flagNum = flagNumbers?[ep.id] ?? ep.episode
            return EpisodeFlagLookup.isRecap(
                episode: ep,
                flagNumber: flagNum,
                absoluteFlags: flags,
                flagsBySeason: flagsBySeason,
                useAbsoluteFlags: useAbsoluteFlags
            )
        }.count
        let upcoming = episodes.filter { states[$0.id]?.unreleased == true }.count

        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                if watched > 0 {
                    Text("\(watched.formatted()) / \(totalCount.formatted()) watched")
                        .font(.polar(13, weight: .semibold).monospacedDigit())
                        .foregroundStyle(palette.ink.opacity(0.85))
                    GeometryReader { geo in
                        ZStack(alignment: .leading) {
                            Capsule().fill(palette.chipFill)
                            Capsule().fill(accent)
                                .frame(width: geo.size.width * Double(watched) / Double(max(totalCount, 1)))
                        }
                    }
                    .frame(width: 70, height: 4)
                } else {
                    Text("\(totalCount.formatted()) episode\(totalCount == 1 ? "" : "s")")
                        .font(.polar(13, weight: .semibold).monospacedDigit())
                        .foregroundStyle(palette.ink.opacity(0.85))
                }
                Spacer(minLength: 4)
            }

            LazyVGrid(columns: [GridItem(.adaptive(minimum: 50, maximum: 64), spacing: 7)], spacing: 7) {
                ForEach(episodes, id: \.id) { ep in
                    tile(ep, state: states[ep.id]!)
                }
            }

            legend(
                upNext: upNextId.map { id in episodes.contains { $0.id == id } } ?? false,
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
        let fill: Color = isUpNext ? PolarColors.pillLight : state.watched ? palette.tileWatchedFill : palette.tileFill
        let textColor: Color = isUpNext ? PolarColors.pillInk : (state.watched ? palette.inkTertiary : palette.ink)

        return Button {
            onPlay(ep)
        } label: {
            ZStack {
                RoundedRectangle(cornerRadius: 8, style: .continuous).fill(fill)
                if state.unreleased {
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(palette.ink.opacity(0.25), style: StrokeStyle(lineWidth: 1, dash: [3, 3]))
                }
                Text("\(num)")
                    .font(.polar(15, weight: .bold).monospacedDigit())
                    .foregroundStyle(textColor)
                    .minimumScaleFactor(0.6)
                if state.watched && !isUpNext {
                    Image(systemName: "checkmark")
                        .font(.polar(8, weight: .heavy))
                        .foregroundStyle(palette.inkSecondary)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
                        .padding(4)
                }
                if filler || recap {
                    Circle()
                        .fill(filler ? Color(hex: 0xF0961C) : Color(hex: 0xF2CF3C))
                        .frame(width: 6, height: 6)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        .padding(5)
                }
                if state.inProgress {
                    GeometryReader { geo in
                        Capsule().fill(isUpNext ? PolarColors.pillInk : accent)
                            .frame(width: max(4, (geo.size.width - 10) * state.fraction), height: 2.5)
                            .position(x: 5 + max(4, (geo.size.width - 10) * state.fraction) / 2, y: geo.size.height - 5)
                    }
                }
            }
            .frame(height: 46)
            .opacity(state.unreleased ? 0.5 : 1)
        }
        .buttonStyle(PosterPressStyle())
        .disabled(state.unreleased)
        .contextMenu {
            episodeContextMenuItems(
                episode: ep,
                state: state,
                model: model,
                onPlay: onPlay,
                onChooseSource: onChooseSource,
                onDownload: onDownload,
                onToggleWatched: onToggleWatched
            )
        } preview: {
            EpisodeTilePreview(episode: ep, displayNumber: num, state: state, rating: ratings["\(ep.season):\(ep.episode)"], filler: filler, recap: recap)
        }
        .accessibilityLabel(
            ["Episode \(num)", ep.title, filler ? "Filler" : "", recap ? "Recap" : "", state.watched ? "Watched" : "", state.unreleased ? "Upcoming" : ""]
                .filter { !$0.isEmpty }.joined(separator: ", ")
        )
    }

    private func legend(upNext: Bool, watched: Bool, filler: Int, recap: Int, upcoming: Bool) -> some View {
        let keys: [(String, Color, Bool)] = [
            ("Up next", PolarColors.pillLight, upNext),
            ("Watched", palette.tileFill, watched),
            ("Filler (\(filler))", Color(hex: 0xF0961C), filler > 0),
            ("Recap (\(recap))", Color(hex: 0xF2CF3C), recap > 0),
            ("Upcoming", palette.ink.opacity(0.3), upcoming),
        ]
        return ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 12) {
                ForEach(keys.filter(\.2), id: \.0) { label, color, _ in
                    HStack(spacing: 5) {
                        RoundedRectangle(cornerRadius: 2.5).fill(color).frame(width: 10, height: 10)
                        Text(label).font(.polar(11, weight: .medium)).foregroundStyle(palette.inkSecondary)
                    }
                }
            }
        }
        .accessibilityHidden(true)
    }
}

/// What a long press on a grid tile shows: the episode's still, name and story.
private struct EpisodeTilePreview: View {
    let episode: Episode
    var displayNumber: UInt32? = nil
    let state: EpisodeState
    let rating: Double?
    let filler: Bool
    let recap: Bool
    @Environment(\.polarSpoilers) private var spoilers

    var body: some View {
        let hidden = !state.watched
        let num = displayNumber ?? episode.episode
        VStack(alignment: .leading, spacing: 8) {
            PolarImage(url: episode.thumbnail, maxPixelSize: 640)
                .frame(width: 300, height: 169)
                .blur(radius: spoilers.blurStills && hidden ? 22 : 0)
                .brightness(spoilers.blurStills && hidden ? -0.3 : 0)
                .scaleEffect(spoilers.blurStills && hidden ? 1.15 : 1)
                .frame(width: 300, height: 169)
                .clipped()
            VStack(alignment: .leading, spacing: 6) {
                Text("\(num). \(episode.title.isEmpty ? "Episode \(num)" : episode.title)")
                    .font(.polar(.headline))
                    .foregroundStyle(PolarColors.ink)
                HStack(spacing: 6) {
                    if let d = state.releaseDate {
                        Text(EpisodeState.fullDate.string(from: d)).font(.polar(.caption)).foregroundStyle(PolarColors.inkSecondary)
                    }
                    if let rating { EpisodeRatingTag(rating: rating) }
                    EpisodeBadges(filler: filler, recap: recap)
                }
                if let overview = episode.overview, !overview.isEmpty, !(spoilers.hideOverviews && hidden) {
                    Text(overview).font(.polar(.footnote)).foregroundStyle(PolarColors.inkSecondary).lineLimit(5)
                }
            }
            .padding(.horizontal, 12)
            .padding(.bottom, 12)
        }
        .frame(width: 300)
        .background(PolarColors.surface)
    }
}
