import PolarKit
import SwiftUI
import UIKit

// MARK: - Smart Search v2 Helpers (Rust-authoritative via `PolarClient.smartSearchV2`)

private enum SmartSearchHelpers {
    struct VibePrompt: Identifiable, Hashable {
        let id: String
        let label: String
        let query: String
    }

    struct QuickRefiner: Identifiable, Hashable {
        let id: String
        let label: String
        let append: String
    }

    static var vibePrompts: [VibePrompt] {
        [
            VibePrompt(
                id: "vibe:christmas",
                label: PolarL10n.string("apple_browse.vibePromptChristmas", defaultValue: "comforting christmas movie"),
                query: "comforting christmas movie"
            ),
            VibePrompt(
                id: "vibe:cozy-anime",
                label: PolarL10n.string("apple_browse.vibePromptCozyAnime", defaultValue: "cozy anime without fighting"),
                query: "cozy anime without fighting"
            ),
            VibePrompt(
                id: "vibe:korean-thriller",
                label: PolarL10n.string("apple_browse.vibePromptKoreanThriller", defaultValue: "slow burn korean revenge thriller"),
                query: "slow burn korean revenge thriller"
            ),
            VibePrompt(
                id: "vibe:inception-funny",
                label: PolarL10n.string("apple_browse.vibePromptInceptionFunny", defaultValue: "like inception but funnier"),
                query: "like inception but funnier"
            ),
            VibePrompt(
                id: "vibe:a24-horror",
                label: PolarL10n.string("apple_browse.vibePromptA24Horror", defaultValue: "a24 slow burn horror"),
                query: "a24 slow burn horror"
            ),
            VibePrompt(
                id: "vibe:fun-scifi",
                label: PolarL10n.string("apple_browse.vibePromptFunSciFi", defaultValue: "fun sci-fi movie not depressing"),
                query: "fun sci-fi movie not depressing"
            ),
        ]
    }

    /// Two chars for Latin scripts; one char for CJK (`searchMinLength` in `searchQuery.ts`).
    static func minLength(for text: String) -> Int {
        for scalar in text.unicodeScalars {
            let v = scalar.value
            if (0x3040...0x30FF).contains(v) || (0x3400...0x9FFF).contains(v) || (0xAC00...0xD7AF).contains(v) {
                return 1
            }
        }
        return 2
    }

    /// Year and runtime metadata line for semantic search cards (`"2003 · 120m"`).
    /// Ratings are rendered separately via `PosterCard` or `PolarInlineRating` so hidden-rating preferences are always honored.
    static func metaSubtitle(for hit: SmartHitFfi?, card: Card) -> String {
        var parts: [String] = []
        if let hit, hit.year > 0 {
            parts.append("\(hit.year)")
        } else if let year = card.releaseInfo?.trimmingCharacters(in: .whitespacesAndNewlines), !year.isEmpty {
            parts.append(year)
        }
        if let hit, hit.runtime > 0 {
            parts.append(
                PolarL10n.format("apple_browse.durationMinutes", defaultValue: "%1$lldm", Int64(hit.runtime))
            )
        }
        return parts.joined(separator: " · ")
    }

    static func reasons(for hit: SmartHitFfi, limit: Int = 2) -> [String] {
        var out: [String] = []
        var seen = Set<String>()
        for raw in hit.matchReasons + hit.whyTags {
            let clean = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !clean.isEmpty else { continue }
            if seen.insert(clean.lowercased()).inserted {
                out.append(clean)
                if out.count >= limit { break }
            }
        }
        return out
    }

    /// Contextual 1-tap refinement pills matching `quickRefinersFor` in `src/lib/catalog/smartSearch.ts`.
    static func quickRefiners(for signals: [SmartSignalFfi]) -> [QuickRefiner] {
        var out: [QuickRefiner] = []
        if !signals.contains(where: { $0.kind == "runtime" }) {
            out.append(QuickRefiner(
                id: "ref:under100",
                label: PolarL10n.string("apple_browse.refinerUnder100m", defaultValue: "+ Under 100m"),
                append: "under 100m"
            ))
        }
        if !signals.contains(where: { $0.id == "exclude:scary" || $0.id == "tone:scary" || $0.id == "genre:horror" }) {
            out.append(QuickRefiner(
                id: "ref:notscary",
                label: PolarL10n.string("apple_browse.refinerNotScary", defaultValue: "+ Not scary"),
                append: "not scary"
            ))
        }
        if !signals.contains(where: { $0.kind == "media" }) {
            out.append(QuickRefiner(
                id: "ref:movies",
                label: PolarL10n.string("apple_browse.refinerMoviesOnly", defaultValue: "+ Movies only"),
                append: "movies"
            ))
        }
        if !signals.contains(where: { $0.kind == "quality" }) {
            out.append(QuickRefiner(
                id: "ref:toprated",
                label: PolarL10n.string("apple_browse.refinerTopRated", defaultValue: "+ Top rated"),
                append: "top rated"
            ))
        }
        if !signals.contains(where: { $0.kind == "media" }) {
            out.append(QuickRefiner(
                id: "ref:anime",
                label: PolarL10n.string("apple_browse.refinerAnime", defaultValue: "+ Anime"),
                append: "anime"
            ))
        }
        return Array(out.prefix(4))
    }

    /// Appends a refinement token to a search query without duplicating an existing phrase.
    static func appendQueryToken(_ current: String, token: String) -> String {
        let base = current.trimmingCharacters(in: .whitespacesAndNewlines)
        let add = token.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !add.isEmpty else { return base }
        guard !base.isEmpty else { return add }
        if base.localizedCaseInsensitiveContains(add) { return base }
        return "\(base) \(add)"
    }

    static func stripWrappingQuotes(_ query: String) -> String {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count >= 3 else { return trimmed }
        if (trimmed.hasPrefix("\"") && trimmed.hasSuffix("\""))
            || (trimmed.hasPrefix("'") && trimmed.hasSuffix("'")) {
            return String(trimmed.dropFirst().dropLast()).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return trimmed
    }

    private static let canonicalNumTokens: [String: String] = [
        "pt": "part",
        "two": "2",
        "ii": "2",
        "three": "3",
        "iii": "3",
        "four": "4",
        "iv": "4",
    ]

    private static let leadingArticles = ["the ", "a ", "an "]

    static func foldSearchTitle(_ raw: String, dropPossessive: Bool = false) -> String {
        var s = raw.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: Locale(identifier: "en_US_POSIX"))
        if dropPossessive {
            s = s
                .replacingOccurrences(of: "'s ", with: " ")
                .replacingOccurrences(of: "’s ", with: " ")
                .replacingOccurrences(of: "`s ", with: " ")
            if s.hasSuffix("'s") || s.hasSuffix("’s") || s.hasSuffix("`s") {
                s = String(s.dropLast(2))
            }
        }
        s = s
            .replacingOccurrences(of: "'", with: "")
            .replacingOccurrences(of: "’", with: "")
            .replacingOccurrences(of: "`", with: "")
            .replacingOccurrences(of: "&", with: " and ")

        var result = ""
        result.reserveCapacity(s.count)
        var lastWasSpace = true
        for scalar in s.unicodeScalars {
            if CharacterSet.alphanumerics.contains(scalar) {
                result.unicodeScalars.append(scalar)
                lastWasSpace = false
            } else if !lastWasSpace {
                result.append(" ")
                lastWasSpace = true
            }
        }
        return result.trimmingCharacters(in: .whitespaces)
    }

    private static func stripLeadingArticle(_ folded: String) -> String {
        for article in leadingArticles where folded.hasPrefix(article) {
            return String(folded.dropFirst(article.count))
        }
        return folded
    }

    private static func canonicalTokens(_ folded: String) -> [String] {
        guard !folded.isEmpty else { return [] }
        return folded.split(separator: " ").map { tok in
            let key = String(tok)
            return canonicalNumTokens[key] ?? key
        }
    }

    private static func pairMatchTier(title nt: String, query nq: String) -> Int {
        guard !nq.isEmpty, !nt.isEmpty else { return 3 }
        let qTokens = canonicalTokens(nq)
        let tTokens = canonicalTokens(nt)
        let cq = qTokens.joined(separator: " ")
        let ct = tTokens.joined(separator: " ")
        let qHasArticle = leadingArticles.contains { nq.hasPrefix($0) }
        let ntNoArt = stripLeadingArticle(nt)
        let ctNoArt = stripLeadingArticle(ct)

        if nt == nq || ct == cq || (!qHasArticle && (ntNoArt == nq || ctNoArt == cq)) {
            return 0
        }
        if nt.hasPrefix("\(nq) ") || ct.hasPrefix("\(cq) ")
            || (!qHasArticle && (ntNoArt.hasPrefix("\(nq) ") || ctNoArt.hasPrefix("\(cq) "))) {
            return 1
        }
        if " \(nt) ".contains(" \(nq) ") || " \(ct) ".contains(" \(cq) ") {
            return 2
        }
        if qTokens.count >= 2 {
            let tSet = Set(tTokens)
            if qTokens.allSatisfy({ tSet.contains($0) }) {
                return 2
            }
        }
        return 3
    }

    /// Lexical title-match tier (`0` exact, `1` prefix/franchise, `2` phrase/all-token, `3` weak),
    /// matching `titleMatchTier` in `src/lib/catalog/smartSearch.ts`.
    static func titleMatchTier(title: String, query: String) -> Int {
        let cleanQ = stripWrappingQuotes(query)
        let nq = foldSearchTitle(cleanQ)
        let nt = foldSearchTitle(title)
        var best = pairMatchTier(title: nt, query: nq)
        if best == 0 { return 0 }

        let nqNoPoss = foldSearchTitle(cleanQ, dropPossessive: true)
        let ntNoPoss = foldSearchTitle(title, dropPossessive: true)
        if nqNoPoss != nq || ntNoPoss != nt {
            best = min(best, pairMatchTier(title: ntNoPoss, query: nqNoPoss))
        }
        return best
    }

    /// Best lexical tier across all known titles of an `AnimeCard` so searching English, Romaji, or Native titles ranks accurately.
    static func bestAnimeTitleMatchTier(for item: AnimeCard, preferredTitle: String, query: String) -> Int {
        var best = titleMatchTier(title: preferredTitle, query: query)
        if best == 0 { return 0 }
        for candidate in [item.name, item.titleEnglish, item.titleRomaji, item.titleNative].compactMap({ $0 }) where !candidate.isEmpty {
            best = min(best, titleMatchTier(title: candidate, query: query))
            if best == 0 { return 0 }
        }
        return best
    }

    static func isTitleOrFranchiseSmartHit(_ hit: SmartHitFfi, query: String) -> Bool {
        if hit.exactTitle { return true }
        if hit.matchReasons.contains(where: { reason in
            let lower = reason.lowercased()
            return lower.contains("exact") || lower.contains("typo") || lower.contains("franchise") || lower.contains("related")
        }) {
            return true
        }
        return titleMatchTier(title: hit.card.name, query: query) <= 2
    }
}

// MARK: - Search View

struct SearchView: View {
    enum ResultScope: String, Hashable {
        case all = "All"
        case movies = "Movies"
        case series = "Shows"
        case anime = "Anime"
        case people = "People"

        var label: String {
            switch self {
            case .all: PolarL10n.string("apple_browse.scopeAll", defaultValue: "All")
            case .movies: L10n.Nav.movies
            case .series: PolarL10n.string("apple_browse.shows", defaultValue: "Shows")
            case .anime: L10n.Nav.anime
            case .people: PolarL10n.string("apple_browse.people", defaultValue: "People")
            }
        }
    }

    private struct RankedSearchCandidate {
        let id: String
        let card: Card
        let bucket: ResultScope
        let tier: Int
        let lexicalTier: Int
        let isAnchor: Bool
        let acclaim: Float
        let sourceOrder: Int
    }

    private enum SearchGlimmerPhase: Equatable {
        case idle
        case searching(semantic: Bool)
        case settled
    }

    private struct GlimmerSyncTrigger: Equatable {
        let hasActiveSearch: Bool
        let key: String
        let isSmartActive: Bool
        let isWorking: Bool
        let hasResults: Bool
        let hasError: Bool
    }

    @Bindable var model: AppModel
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.polarAccent) private var accent
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarToast) private var polarToast
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarL10n) private var polarL10n

    @AppStorage("polarity.prefs.animeTitles") private var animeTitles = "english"
    @AppStorage("polarity.prefs.animeScoreFormat") private var animeScoreFormat = "ten"

    @State private var query = ""
    @State private var isSearchPresented = false
    @State private var committedQuery = ""
    @State private var forceLiteralQuery: String?
    @State private var results: SearchResponse?
    @State private var resultsQuery = ""
    @State private var loadedScopeKey = ""
    @State private var smartOutput: SmartSearchOutputFfi?
    @State private var hydratedById: [String: Card] = [:]
    @State private var animeResults: [AnimeCard] = []
    @State private var animeResultsQuery = ""
    @State private var searchingPhaseA = false
    @State private var searchingPhaseB = false
    @State private var searchError: String?
    @State private var retryNonce = 0
    @State private var scope: ResultScope = .all
    @State private var excludedSignalIDs: [String] = []
    @State private var activePivot: SmartPivotInput?
    @State private var glimmerPhase: SearchGlimmerPhase = .idle
    @State private var doneRingNonce = 0
    @State private var glimmerSearchStartDate: Date?
    @State private var lastGlimmerKey = ""
    @State private var lastGlimmerDoneKey = ""
    @State private var glimmerStartedByJump = false
    @State private var previousTrimmedLength = 0
    @State private var glimmerSettleTask: Task<Void, Never>?
    @State private var trendingPicks: [Card] = []
    @State private var loadingTrending = true
    @State private var trendingError: String?
    @State private var trendingFilteredAllByLimit = false
    @State private var selectedPerson: SelectedPersonItem?
    @State private var pendingDrawerCard: Card?
    @State private var pendingQuickPlayCard: Card?
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingId: String?

    private static let quickGenres = ["Action", "Comedy", "Drama", "Sci-Fi", "Horror", "Thriller", "Romance", "Documentary"]

    private var isRegularWidth: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var usesTwoColumnRows: Bool {
        isRegularWidth || verticalSizeClass == .compact
    }

    private var horizontalGutter: CGFloat {
        isRegularWidth ? 26 : PolarSpacing.md
    }

    private var shelfPosterWidth: CGFloat {
        isRegularWidth ? max(164, cardStyle.posterWidth) : cardStyle.posterWidth
    }

    private var shelfSpacing: CGFloat {
        isRegularWidth ? 16 : PolarSpacing.xs
    }

    private var columns: [GridItem] {
        let baseMin: CGFloat = isRegularWidth ? 140 : 104
        let adjustedMin: CGFloat = cardStyle.posterWidth > 120 ? (isRegularWidth ? 164 : 124) : baseMin
        let spacing: CGFloat = isRegularWidth ? 16 : 10
        return [GridItem(.adaptive(minimum: adjustedMin, maximum: adjustedMin * 1.5), spacing: spacing)]
    }

    private var peopleGridColumns: [GridItem] {
        [GridItem(.adaptive(minimum: isRegularWidth ? 116 : 92), spacing: isRegularWidth ? 18 : 14)]
    }

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var cleanTrimmedQuery: String {
        SmartSearchHelpers.stripWrappingQuotes(trimmedQuery)
    }

    private var isForcedLiteral: Bool {
        guard let forced = forceLiteralQuery, !forced.isEmpty else { return false }
        return forced.caseInsensitiveCompare(cleanTrimmedQuery) == .orderedSame
    }

    private var hasActiveSearch: Bool {
        activePivot != nil || cleanTrimmedQuery.count >= SmartSearchHelpers.minLength(for: cleanTrimmedQuery)
    }

    private var searchScopeKey: String {
        "\(model.client != nil ? "1" : "0")|\(model.indexSource)|\(model.settings.language)|\(model.accountStatus.activeProfileId ?? "")|\(activeViewingLimit.cacheKey)"
    }

    private var activeViewingLimit: ViewingLimit {
        ViewingLimit.active(for: model)
    }

    // MARK: - Race-Free Query-Matched Live Results

    private var liveResultsMatchingQuery: SearchResponse? {
        guard activePivot == nil, !committedQuery.isEmpty, resultsQuery == committedQuery else { return nil }
        return results
    }

    private var liveAnimeMatchingQuery: [AnimeCard]? {
        guard activePivot == nil, !committedQuery.isEmpty, animeResultsQuery == committedQuery else { return nil }
        return animeResults
    }

    private var smartHits: [SmartHitFfi] {
        let raw = smartOutput?.hits ?? []
        let viewing = activeViewingLimit
        guard viewing.isRestricted else { return raw }
        return raw.filter { viewing.isAllowed(certBucket: $0.certBucket) }
    }

    private var smartNeighbors: [SmartHitFfi] {
        let raw = smartOutput?.neighbors ?? []
        let viewing = activeViewingLimit
        guard viewing.isRestricted else { return raw }
        return raw.filter { viewing.isAllowed(certBucket: $0.certBucket) }
    }

    private var activeSignals: [SmartSignalFfi] {
        let raw = smartOutput?.signals ?? []
        guard !excludedSignalIDs.isEmpty else { return raw }
        return raw.filter { !excludedSignalIDs.contains($0.id) }
    }

    private var hasNonAnimeMediaSignal: Bool {
        activeSignals.contains { $0.kind == "media" && !$0.id.hasPrefix("media:anime") }
    }

    private var onlyAnimeSignal: Bool {
        activeSignals.contains { $0.id == "media:anime" || $0.id == "media:anime_movie" || $0.id == "media:anime_series" }
    }

    private var activeRelaxations: [SmartRelaxationFfi] {
        smartOutput?.relaxations ?? []
    }

    private var quickRefiners: [SmartSearchHelpers.QuickRefiner] {
        guard isSemanticMode else { return [] }
        return SmartSearchHelpers.quickRefiners(for: activeSignals)
    }

    private static let knownGenreQueries: Set<String> = [
        "action", "adventure", "animation", "anime", "comedy", "crime", "documentary",
        "drama", "ecchi", "family", "fantasy", "history", "horror", "isekai", "josei",
        "kids", "mahou shoujo", "martial arts", "mecha", "military", "music", "mystery",
        "news", "psychological", "reality", "romance", "school", "sci-fi", "science fiction",
        "seinen", "shoujo", "shounen", "slice of life", "soap", "sports", "supernatural",
        "super power", "talk", "thriller", "war", "western",
    ]

    private var nonEntitySignals: [SmartSignalFfi] {
        activeSignals.filter { $0.kind != "entity" }
    }

    private var isPureGenreQuery: Bool {
        guard activePivot == nil, !cleanTrimmedQuery.isEmpty else { return false }
        return Self.knownGenreQueries.contains(cleanTrimmedQuery.lowercased())
    }

    /// Mirrors `liveHasDirectTitleMatch` in `src/lib/catalog/useUnifiedSearch.ts` (commit `7e78566e`):
    /// when TMDB/Cinemeta/AniList returned an exact or word-boundary prefix match (`tier <= 1`),
    /// plain queries stay in title search mode rather than switching into semantic vibe mode.
    private var liveHasDirectTitleMatch: Bool {
        guard activePivot == nil,
              cleanTrimmedQuery.count >= SmartSearchHelpers.minLength(for: cleanTrimmedQuery) else {
            return false
        }
        let isDirect: (String) -> Bool = { name in
            SmartSearchHelpers.titleMatchTier(title: name, query: cleanTrimmedQuery) <= 1
        }
        if let live = liveResultsMatchingQuery {
            if live.movies.contains(where: { isDirect($0.name) })
                || live.series.contains(where: { isDirect($0.name) }) {
                return true
            }
        }
        if !hasNonAnimeMediaSignal, let liveAnime = liveAnimeMatchingQuery {
            if liveAnime.contains(where: { anime in
                let display = formattedAnimeCard(anime).name
                return SmartSearchHelpers.bestAnimeTitleMatchTier(
                    for: anime,
                    preferredTitle: display,
                    query: cleanTrimmedQuery
                ) <= 1
            }) {
                return true
            }
        }
        return false
    }

    private var hasExplicitConstraint: Bool {
        activePivot != nil
            || smartOutput?.intentKind == "pivotLike"
            || smartOutput?.intentKind == "filterBrowse"
            || !nonEntitySignals.isEmpty
    }

    private var smartHighConfNonTitle: Bool {
        guard !isForcedLiteral, let out = smartOutput else { return false }
        let onlyEntitySignals = !activeSignals.isEmpty && nonEntitySignals.isEmpty
        return out.confidence >= 0.80
            && !out.shouldFetchLiveText
            && (out.intentKind == "pivotLike"
                || out.intentKind == "filterBrowse"
                || (out.intentKind == "semanticVibe" && !onlyEntitySignals))
    }

    private var liveSettledEmpty: Bool {
        guard activePivot == nil, let out = smartOutput else { return false }
        let wantedLive = out.shouldFetchLiveText || isForcedLiteral || isPureGenreQuery
        guard wantedLive, !searchingPhaseB else { return false }
        let liveEmpty: Bool = {
            if let live = liveResultsMatchingQuery {
                return live.movies.isEmpty && live.series.isEmpty && live.people.isEmpty
            }
            return searchError != nil
        }()
        let animeEmpty = hasNonAnimeMediaSignal || (liveAnimeMatchingQuery?.isEmpty ?? true)
        return liveEmpty && animeEmpty
    }

    private var semanticFallbackOnEmptyLive: Bool {
        guard !isPureGenreQuery, !isForcedLiteral, liveSettledEmpty, let out = smartOutput else { return false }
        let wordCount = cleanTrimmedQuery.split(whereSeparator: \.isWhitespace).count
        return !smartHits.isEmpty
            && out.intentKind == "semanticVibe"
            && out.confidence >= 0.48
            && (wordCount >= 3 || !activeSignals.isEmpty)
    }

    private var smartConfident: Bool {
        if activePivot != nil || semanticFallbackOnEmptyLive { return true }
        guard let out = smartOutput, out.confidence >= 0.65 else { return false }
        return !smartHits.isEmpty
            || !activeRelaxations.isEmpty
            || !nonEntitySignals.isEmpty
            || out.intentKind == "filterBrowse"
    }

    private var isSemanticMode: Bool {
        guard !isPureGenreQuery, !isForcedLiteral, smartConfident else { return false }
        let kind = smartOutput?.intentKind ?? ""
        let rawSemantic = activePivot != nil
            || kind == "semanticVibe"
            || kind == "filterBrowse"
            || kind == "pivotLike"
            || (!nonEntitySignals.isEmpty && kind != "exactTitle" && kind != "fuzzyTitle" && kind != "person")
        guard rawSemantic else { return false }
        return !(liveHasDirectTitleMatch && !hasExplicitConstraint && !smartHighConfNonTitle)
    }

    private var usesLocalSmartResults: Bool {
        if activePivot != nil { return true }
        if isForcedLiteral { return liveResultsMatchingQuery == nil }
        guard let out = smartOutput else { return false }
        return !out.shouldFetchLiveText || liveResultsMatchingQuery == nil
    }

    private var hitById: [String: SmartHitFfi] {
        var map: [String: SmartHitFfi] = [:]
        for h in smartHits { map[h.card.id] = h }
        for h in smartNeighbors where map[h.card.id] == nil { map[h.card.id] = h }
        return map
    }

    private func upgradedCard(_ hit: SmartHitFfi) -> Card {
        if let hydrated = hydratedById[hit.card.id] { return hydrated }
        if let live = liveResultsMatchingQuery?.movies.first(where: { $0.id == hit.card.id })
            ?? liveResultsMatchingQuery?.series.first(where: { $0.id == hit.card.id }) {
            return live
        }
        return hit.card
    }

    /// Converts a Rust `SmartHitFfi` with `mediaType == "anime"` into an `AnimeCard`,
    /// preserving live/hydrated artwork and anime drawer metadata (`useUnifiedSearch.ts:601-608`).
    private func smartHitToAnimeCard(_ hit: SmartHitFfi) -> AnimeCard {
        let card = upgradedCard(hit)
        if let live = liveAnimeMatchingQuery?.first(where: { $0.id == card.id }) {
            return AnimeCard(
                id: live.id,
                kind: live.kind,
                name: live.name,
                titleEnglish: live.titleEnglish,
                titleRomaji: live.titleRomaji,
                titleNative: live.titleNative,
                poster: live.poster ?? card.poster,
                background: live.background ?? card.background,
                description: live.description,
                year: live.year ?? (hit.year > 0 ? hit.year : nil),
                score: live.score ?? card.rating.flatMap(Float.init),
                genres: live.genres,
                format: live.format,
                status: live.status,
                episodes: live.episodes,
                duration: live.duration ?? (hit.runtime > 0 ? UInt32(hit.runtime) : nil),
                seasonHint: live.seasonHint,
                seasonLabel: live.seasonLabel,
                airingAt: live.airingAt,
                airingEpisode: live.airingEpisode,
                airingLabel: live.airingLabel,
                malId: live.malId,
                anilistId: live.anilistId,
                kitsuId: live.kitsuId,
                mature: live.mature,
                posterFallback: live.posterFallback,
                logo: live.logo ?? card.logo
            )
        }
        let parsedAnilist: UInt32? = card.id.hasPrefix("anilist:") ? UInt32(card.id.dropFirst("anilist:".count)) : nil
        let parsedMal: UInt32? = card.id.hasPrefix("mal:") ? UInt32(card.id.dropFirst("mal:".count)) : nil
        let parsedKitsu: UInt32? = card.id.hasPrefix("kitsu:") ? UInt32(card.id.dropFirst("kitsu:".count)) : nil
        let ratingNum = card.rating.flatMap { Float($0) }
        let parsedYear: UInt16? = hit.year > 0 ? hit.year : card.releaseInfo.flatMap { UInt16($0.prefix(4)) }
        return AnimeCard(
            id: card.id,
            kind: hit.isMovie ? "movie" : "series",
            name: card.name,
            titleEnglish: card.name,
            titleRomaji: nil,
            titleNative: nil,
            poster: card.poster,
            background: card.background,
            description: nil,
            year: parsedYear,
            score: ratingNum,
            genres: [],
            format: hit.isMovie ? "MOVIE" : "TV",
            status: nil,
            episodes: nil,
            duration: hit.runtime > 0 ? UInt32(hit.runtime) : nil,
            seasonHint: nil,
            seasonLabel: nil,
            airingAt: nil,
            airingEpisode: nil,
            airingLabel: nil,
            malId: parsedMal,
            anilistId: parsedAnilist,
            kitsuId: parsedKitsu,
            mature: hit.certBucket >= 5,
            posterFallback: nil,
            logo: card.logo
        )
    }

    private func formattedAnimeCard(_ item: AnimeCard) -> Card {
        AnimeCatalogHelpers.card(for: item, titlePreference: animeTitles, scoreFormat: animeScoreFormat)
    }

    private var filteredAnime: [AnimeCard] {
        guard !hasNonAnimeMediaSignal else { return [] }
        var out: [AnimeCard] = []
        var seen = Set<String>()
        if usesLocalSmartResults || isSemanticMode {
            for hit in smartHits where hit.mediaType == "anime" {
                let anime = smartHitToAnimeCard(hit)
                if seen.insert(anime.id).inserted {
                    out.append(anime)
                }
            }
            if !isSemanticMode, let liveAnime = liveAnimeMatchingQuery {
                for item in liveAnime where seen.insert(item.id).inserted {
                    out.append(item)
                }
            }
            return out
        }
        for item in liveAnimeMatchingQuery ?? [] where seen.insert(item.id).inserted {
            out.append(item)
        }
        let activeQ = committedQuery.isEmpty ? cleanTrimmedQuery : committedQuery
        for hit in smartHits where hit.mediaType == "anime" {
            guard !seen.contains(hit.card.id) else { continue }
            guard SmartSearchHelpers.isTitleOrFranchiseSmartHit(hit, query: activeQ) else { continue }
            let anime = smartHitToAnimeCard(hit)
            if seen.insert(anime.id).inserted {
                out.append(anime)
            }
        }
        return out
    }

    private var animeById: [String: AnimeCard] {
        var map: [String: AnimeCard] = [:]
        for item in filteredAnime {
            map[item.id] = item
        }
        for hit in smartHits where hit.mediaType == "anime" && map[hit.card.id] == nil {
            map[hit.card.id] = smartHitToAnimeCard(hit)
        }
        for hit in smartNeighbors where hit.mediaType == "anime" && map[hit.card.id] == nil {
            map[hit.card.id] = smartHitToAnimeCard(hit)
        }
        return map
    }

    private var animeIdSet: Set<String> {
        Set(filteredAnime.map(\.id))
    }

    private var filteredMovies: [Card] {
        guard !onlyAnimeSignal else { return [] }
        if usesLocalSmartResults || isSemanticMode {
            var seen = Set<String>()
            return smartHits
                .filter { $0.mediaType == "movie" }
                .map(upgradedCard)
                .filter { seen.insert($0.id).inserted }
        }
        var seen = Set<String>()
        return (liveResultsMatchingQuery?.movies ?? [])
            .filter { !animeIdSet.contains($0.id) && seen.insert($0.id).inserted }
    }

    private var filteredSeries: [Card] {
        guard !onlyAnimeSignal else { return [] }
        if usesLocalSmartResults || isSemanticMode {
            var seen = Set<String>()
            return smartHits
                .filter { $0.mediaType == "series" }
                .map(upgradedCard)
                .filter { seen.insert($0.id).inserted }
        }
        var seen = Set<String>()
        return (liveResultsMatchingQuery?.series ?? [])
            .filter { !animeIdSet.contains($0.id) && seen.insert($0.id).inserted }
    }

    private var filteredPeople: [PersonResult] {
        liveResultsMatchingQuery?.people ?? []
    }

    /// Unified Top Results:
    /// - Semantic / filter / pivot / local Phase A mode: strictly preserves Rust `smartHits` order (including anime).
    /// - Navigational mode with live results: unifies Movies, Shows, AND Anime across lexical tiers 0..3 with
    ///   anchor / exact-title priority so exact anime matches appear at the top of Top Results.
    private var topInterleaved: [Card] {
        // Local semantic / filter / pivot / pre-live mode: preserve exact Rust ordering with zero reordering.
        if usesLocalSmartResults || isSemanticMode {
            var out: [Card] = []
            var seen = Set<String>()
            for hit in smartHits {
                if hit.mediaType == "anime" {
                    guard !hasNonAnimeMediaSignal else { continue }
                    let anime = animeById[hit.card.id] ?? smartHitToAnimeCard(hit)
                    let card = formattedAnimeCard(anime)
                    if seen.insert(card.id).inserted { out.append(card) }
                } else {
                    guard !onlyAnimeSignal else { continue }
                    let card = upgradedCard(hit)
                    if seen.insert(card.id).inserted { out.append(card) }
                }
            }
            if !isSemanticMode {
                for anime in filteredAnime {
                    let card = formattedAnimeCard(anime)
                    if seen.insert(card.id).inserted { out.append(card) }
                }
            }
            return out
        }

        // Navigational mode: rank Shows, Movies, AND Anime together by lexical match tier + anchor priority.
        let activeQ = committedQuery.isEmpty ? cleanTrimmedQuery : committedQuery
        let anchorId = smartOutput?.anchorId
        let isPersonIntent = smartOutput?.intentKind == "person"
        let smartLookup = hitById

        var byId: [String: RankedSearchCandidate] = [:]
        var seq = 0

        func addCandidate(
            id: String,
            card: Card,
            bucket: ResultScope,
            lexicalTier: Int,
            hit: SmartHitFfi?
        ) {
            guard byId[id] == nil else { return }
            var tier = lexicalTier
            if hit?.exactTitle == true {
                tier = 0
            } else if id == anchorId {
                tier = min(tier, 1)
            } else if tier > 1, hit?.matchReasons.contains(where: { $0.localizedCaseInsensitiveContains("franchise") }) == true {
                tier = 1
            }
            byId[id] = RankedSearchCandidate(
                id: id,
                card: card,
                bucket: bucket,
                tier: tier,
                lexicalTier: lexicalTier,
                isAnchor: id == anchorId,
                acclaim: hit?.acclaim ?? 0,
                sourceOrder: seq
            )
            seq += 1
        }

        // Interleave live shows and movies as source order baseline.
        let s = filteredSeries
        let m = filteredMovies
        for i in 0..<max(s.count, m.count) {
            if i < s.count {
                let card = s[i]
                addCandidate(
                    id: card.id,
                    card: card,
                    bucket: .series,
                    lexicalTier: SmartSearchHelpers.titleMatchTier(title: card.name, query: activeQ),
                    hit: smartLookup[card.id]
                )
            }
            if i < m.count {
                let card = m[i]
                addCandidate(
                    id: card.id,
                    card: card,
                    bucket: .movies,
                    lexicalTier: SmartSearchHelpers.titleMatchTier(title: card.name, query: activeQ),
                    hit: smartLookup[card.id]
                )
            }
        }

        // Include filtered anime in the exact same tiered navigational ranking!
        for anime in filteredAnime {
            let displayCard = formattedAnimeCard(anime)
            addCandidate(
                id: anime.id,
                card: displayCard,
                bucket: .anime,
                lexicalTier: SmartSearchHelpers.bestAnimeTitleMatchTier(for: anime, preferredTitle: displayCard.name, query: activeQ),
                hit: smartLookup[anime.id]
            )
        }

        // Merge direct-match local Phase A hits (never semantic-neighbor pollution).
        for hit in smartHits where byId[hit.card.id] == nil {
            let keep = isPersonIntent
                ? !hit.matchReasons.isEmpty
                : SmartSearchHelpers.isTitleOrFranchiseSmartHit(hit, query: activeQ)
            guard keep else { continue }
            if hit.mediaType == "anime" {
                guard !hasNonAnimeMediaSignal else { continue }
                let anime = animeById[hit.card.id] ?? smartHitToAnimeCard(hit)
                let displayCard = formattedAnimeCard(anime)
                addCandidate(
                    id: anime.id,
                    card: displayCard,
                    bucket: .anime,
                    lexicalTier: SmartSearchHelpers.bestAnimeTitleMatchTier(for: anime, preferredTitle: displayCard.name, query: activeQ),
                    hit: hit
                )
            } else {
                guard !onlyAnimeSignal else { continue }
                let card = upgradedCard(hit)
                let bucket: ResultScope = hit.mediaType == "movie" ? .movies : .series
                addCandidate(
                    id: card.id,
                    card: card,
                    bucket: bucket,
                    lexicalTier: SmartSearchHelpers.titleMatchTier(title: card.name, query: activeQ),
                    hit: hit
                )
            }
        }

        let all = Array(byId.values)

        func rankWithinTier(_ a: RankedSearchCandidate, _ b: RankedSearchCandidate) -> Bool {
            if a.isAnchor != b.isAnchor { return a.isAnchor }
            if a.lexicalTier != b.lexicalTier { return a.lexicalTier < b.lexicalTier }
            if a.acclaim != b.acclaim { return a.acclaim > b.acclaim }
            return a.sourceOrder < b.sourceOrder
        }

        func interleaveTier(_ list: [RankedSearchCandidate]) -> [RankedSearchCandidate] {
            let shows = list.filter { $0.bucket == .series }.sorted(by: rankWithinTier)
            let movies = list.filter { $0.bucket == .movies }.sorted(by: rankWithinTier)
            let anime = list.filter { $0.bucket == .anime }.sorted(by: rankWithinTier)
            var merged: [RankedSearchCandidate] = []
            let maxCount = max(shows.count, max(movies.count, anime.count))
            for i in 0..<maxCount {
                if i < shows.count { merged.append(shows[i]) }
                if i < movies.count { merged.append(movies[i]) }
                if i < anime.count { merged.append(anime[i]) }
            }
            return merged
        }

        let tier0 = all.filter { $0.tier == 0 }.sorted(by: rankWithinTier)
        let tier1 = interleaveTier(all.filter { $0.tier == 1 })
        let tier2 = interleaveTier(all.filter { $0.tier == 2 })
        let tier3 = interleaveTier(all.filter { $0.tier >= 3 })

        return Array((tier0 + tier1 + tier2 + tier3).prefix(36).map(\.card))
    }

    private var availableScopes: [ResultScope] {
        var opts: [ResultScope] = [.all]
        if !filteredMovies.isEmpty { opts.append(.movies) }
        if !filteredSeries.isEmpty { opts.append(.series) }
        if !filteredAnime.isEmpty { opts.append(.anime) }
        if !filteredPeople.isEmpty { opts.append(.people) }
        return opts
    }

    private func scopeCount(for entry: ResultScope) -> Int {
        switch entry {
        case .all:
            return topInterleaved.isEmpty ? filteredPeople.count : topInterleaved.count
        case .movies:
            return filteredMovies.count
        case .series:
            return filteredSeries.count
        case .anime:
            return filteredAnime.count
        case .people:
            return filteredPeople.count
        }
    }

    static func resolveEffectiveScope(selected: ResultScope, available: [ResultScope]) -> ResultScope {
        available.contains(selected) ? selected : .all
    }

    private var effectiveScope: ResultScope {
        Self.resolveEffectiveScope(selected: scope, available: availableScopes)
    }

    private var searching: Bool {
        searchingPhaseA || (searchingPhaseB && topInterleaved.isEmpty && filteredAnime.isEmpty && filteredPeople.isEmpty)
    }

    private var hasAnySearchResults: Bool {
        !topInterleaved.isEmpty
            || !filteredMovies.isEmpty
            || !filteredSeries.isEmpty
            || !filteredAnime.isEmpty
            || !filteredPeople.isEmpty
    }

    private var isSemanticStripActive: Bool {
        isSemanticMode || activePivot != nil
    }

    /// Mirrors Desktop `useUnifiedSearch.ts` (commit `7e78566e`):
    /// stays completely idle on normal title searches and only activates when the query is genuinely
    /// in semantic/vibe/filter/pivot mode or triggered an inline typo correction.
    private var isSmartGlimmerActive: Bool {
        guard hasActiveSearch else { return false }
        if isSemanticMode { return true }
        if !isForcedLiteral,
           smartOutput?.intentKind == "fuzzyTitle",
           let corrected = smartOutput?.correctedTitle,
           !corrected.isEmpty {
            return true
        }
        return false
    }

    private var isGlimmerWorking: Bool {
        guard hasActiveSearch, model.client != nil else { return false }
        return searchingPhaseA || searchingPhaseB || committedQuery != cleanTrimmedQuery
    }

    private var isGlimmerSearching: Bool {
        if case .searching = glimmerPhase { return true }
        return false
    }

    private var isGlimmerSearchingSemantic: Bool {
        glimmerPhase == .searching(semantic: true)
    }

    private var glimmerSyncTrigger: GlimmerSyncTrigger {
        let key = "\(cleanTrimmedQuery.lowercased())|\(activePivot?.anchorId ?? "")|\(excludedSignalIDs.joined(separator: ","))|\(isForcedLiteral ? "lit" : "auto")"
        return GlimmerSyncTrigger(
            hasActiveSearch: hasActiveSearch,
            key: key,
            isSmartActive: isSmartGlimmerActive,
            isWorking: isGlimmerWorking,
            hasResults: hasAnySearchResults,
            hasError: searchError != nil && !hasAnySearchResults
        )
    }

    private var activeTitleCategoryCount: Int {
        [filteredMovies.isEmpty, filteredSeries.isEmpty, filteredAnime.isEmpty].filter { !$0 }.count
    }

    private var deduplicatedNeighbors: [Card] {
        let topIds = Set(topInterleaved.map(\.id))
        var seen = Set<String>()
        var out: [Card] = []
        for hit in smartNeighbors {
            guard !topIds.contains(hit.card.id) else { continue }
            if hit.mediaType == "anime" {
                guard !hasNonAnimeMediaSignal else { continue }
                let anime = animeById[hit.card.id] ?? smartHitToAnimeCard(hit)
                let card = formattedAnimeCard(anime)
                if seen.insert(card.id).inserted { out.append(card) }
            } else {
                let card = upgradedCard(hit)
                if seen.insert(card.id).inserted { out.append(card) }
            }
        }
        return out
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: PolarSpacing.lg) {
                if trimmedQuery.isEmpty && activePivot == nil {
                    idleContent
                } else if !hasActiveSearch {
                    PolarEmptyState(
                        icon: "magnifyingglass",
                        title: PolarL10n.string("apple_browse.keepTypingTitle", defaultValue: "Keep Typing"),
                        message: PolarL10n.string(
                            "apple_browse.keepTypingMessage",
                            defaultValue: "Type at least 2 letters to search shows, movies, anime, and people."
                        ),
                        compact: true
                    )
                    .padding(.top, 32)
                } else {
                    searchResultsContent
                }
            }
            .padding(.vertical, PolarSpacing.md)
        }
        .polarImmediateScrollTouches()
        .background {
            SmartSearchBarShimmerAttachment(
                isActive: hasActiveSearch,
                isSearching: isGlimmerSearching,
                isSemantic: isGlimmerSearchingSemantic,
                doneRingNonce: doneRingNonce,
                queryText: query,
                isSearchPresented: isSearchPresented
            )
        }
        .background {
            SearchCancelObserver {
                clearPivotOnSearchCancel()
            }
        }
        .background {
            Button(action: { isSearchPresented = true }) {
                EmptyView()
            }
            .keyboardShortcut("f", modifiers: .command)
            .frame(width: 0, height: 0)
            .accessibilityHidden(true)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(L10n.Nav.search)
        .navigationBarTitleDisplayMode(.large)
        .searchable(
            text: $query,
            isPresented: $isSearchPresented,
            placement: .navigationBarDrawer(displayMode: .always),
            prompt: activePivot?.anchorTitle.map {
                PolarL10n.format("apple_browse.refineLikePrompt", defaultValue: "Refine like %1$@…", $0)
            } ?? PolarL10n.string("apple_browse.searchPrompt", defaultValue: "Titles, vibes, or describe a plot…")
        )
        .onChange(of: searchScopeKey) { _, next in
            resetScopedSearchStateIfNeeded(for: next)
        }
        .onChange(of: isSearchPresented) { wasPresented, nowPresented in
            if wasPresented && !nowPresented {
                clearPivotOnSearchCancel()
            }
        }
        .sheet(item: $selectedPerson, onDismiss: {
            if let card = pendingDrawerCard {
                pendingDrawerCard = nil
                drawer?.open(card: card)
            } else if let quickCard = pendingQuickPlayCard {
                pendingQuickPlayCard = nil
                Task { await quickPlay(quickCard) }
            }
        }) { item in
            PersonDetailSheet(
                person: item.person,
                model: model,
                onSelectCard: { card in
                    pendingDrawerCard = card
                    selectedPerson = nil
                },
                onQuickPlayCard: { card in
                    pendingQuickPlayCard = card
                    selectedPerson = nil
                }
            )
            .overlay {
                if let polarToast {
                    PolarToastOverlay(center: polarToast, bottomClearance: 12)
                }
            }
            .presentationDetents([.large])
            .presentationDragIndicator(.visible)
            .presentationBackground(PolarColors.sheet)
            .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
            .polarPreferences(model.appearancePreferences)
            .environment(\.polarToast, polarToast)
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
            .polarPreferences(model.appearancePreferences)
            .environment(\.polarToast, polarToast)
        }
        .onSubmit(of: .search) {
            if cleanTrimmedQuery.count >= SmartSearchHelpers.minLength(for: cleanTrimmedQuery) {
                model.recordSearch(cleanTrimmedQuery)
            }
        }
        .onChange(of: trimmedQuery) { oldVal, newVal in
            if oldVal != newVal {
                excludedSignalIDs = []
                scope = .all
                let newClean = SmartSearchHelpers.stripWrappingQuotes(newVal)
                if let forced = forceLiteralQuery, forced.caseInsensitiveCompare(newClean) != .orderedSame {
                    forceLiteralQuery = nil
                }
            }
        }
        // Phase A: Instant local Rust `smartSearchV2` (65ms debounce) — paints results immediately without waiting for network.
        .task(id: "\(trimmedQuery)|\(isForcedLiteral ? "lit" : "auto")|\(excludedSignalIDs.joined(separator: ","))|\(activePivot?.anchorId ?? "")|\(retryNonce)|\(searchScopeKey)") {
            let scopeKey = searchScopeKey
            resetScopedSearchStateIfNeeded(for: scopeKey)

            let trimmed = trimmedQuery
            let clean = cleanTrimmedQuery
            let forcedLiteral = isForcedLiteral
            let pivotSnapshot = activePivot
            let viewing = activeViewingLimit

            guard hasActiveSearch else {
                committedQuery = ""
                results = nil
                resultsQuery = ""
                smartOutput = nil
                hydratedById = [:]
                animeResults = []
                animeResultsQuery = ""
                searchError = nil
                searchingPhaseA = false
                searchingPhaseB = false
                scope = .all
                excludedSignalIDs = []
                forceLiteralQuery = nil
                return
            }

            searchingPhaseA = true
            searchError = nil
            if excludedSignalIDs.isEmpty && pivotSnapshot == nil && !forcedLiteral {
                try? await Task.sleep(for: .milliseconds(65))
            }
            guard !Task.isCancelled, searchScopeKey == scopeKey else { return }
            guard let client = model.client else {
                searchingPhaseA = false
                searchingPhaseB = false
                return
            }

            let smartQueryString = forcedLiteral && !clean.isEmpty ? "\"\(clean)\"" : trimmed
            let pivotReq = pivotSnapshot.map {
                SmartPivotInput(anchorId: $0.anchorId, anchorTitle: $0.anchorTitle, modifier: trimmed)
            }
            let req = SmartSearchRequestFfi(
                query: smartQueryString,
                limit: 36,
                excludeSignals: excludedSignalIDs,
                allowAnime: true,
                certMax: viewing.certMaxBucket,
                hideUnrated: viewing.hideUnrated,
                pivot: pivotReq
            )
            let out = await client.smartSearchV2(req: req)
            guard !Task.isCancelled, searchScopeKey == scopeKey else { return }

            let shouldFetchLive = (out.shouldFetchLiveText || forcedLiteral) && pivotSnapshot == nil && !clean.isEmpty

            ViewingLimitCertificationResolver.shared.seed(from: out.hits + out.neighbors)
            committedQuery = clean
            smartOutput = out
            searchingPhaseA = false

            // Eliminate cross-query stale-data race: immediately clear live caches whenever query changes
            // or when semantic/pivot mode suppresses live text search.
            if !shouldFetchLive || resultsQuery != clean {
                results = nil
                resultsQuery = ""
            }
            if !shouldFetchLive || animeResultsQuery != clean {
                animeResults = []
                animeResultsQuery = ""
            }

            await prefetchSearchResultArtwork()
            guard !Task.isCancelled else { return }

            // Phase B (non-blocking): intent-gated in-place hydration OR live text search.
            searchingPhaseB = true
            if !shouldFetchLive {
                // High-confidence local semantic/filter/pivot/fuzzy mode: hydrate visible IDs strictly in-place.
                let allowedHits = viewing.isRestricted
                    ? out.hits.filter { viewing.isAllowed(certBucket: $0.certBucket) }
                    : out.hits
                let allowedNeighbors = viewing.isRestricted
                    ? out.neighbors.filter { viewing.isAllowed(certBucket: $0.certBucket) }
                    : out.neighbors
                let hydrateReq = Array((allowedHits + allowedNeighbors.prefix(6)).prefix(24)).map { hit in
                    HydrateItemFfi(
                        id: hit.card.id,
                        mediaType: hit.mediaType,
                        tmdbId: nil,
                        anilistId: nil
                    )
                }
                if !hydrateReq.isEmpty {
                    let upgraded = await client.hydrateSmartHits(ids: hydrateReq)
                    if !Task.isCancelled {
                        var map = hydratedById
                        for c in upgraded { map[c.id] = c }
                        hydratedById = map
                        await prefetchSearchResultArtwork()
                    }
                }
                if !Task.isCancelled { searchingPhaseB = false }
            } else {
                // Navigational / Person / Low-confidence mode: fetch live TMDB + AniList after short coalesce.
                try? await Task.sleep(for: .milliseconds(150))
                guard !Task.isCancelled else { return }

                let excludeAnime = out.signals.contains {
                    !excludedSignalIDs.contains($0.id) && $0.kind == "media" && !$0.id.hasPrefix("media:anime")
                }
                async let mainSearch: Result<SearchResponse, Error> = {
                    do { return .success(try await client.search(query: clean)) }
                    catch { return .failure(error) }
                }()
                async let animeSearch: [AnimeCard] = {
                    guard !excludeAnime, out.intentKind != "person" else { return [] }
                    let filter = AnimeBrowseFilter(
                        search: clean,
                        genre: "",
                        season: "",
                        year: 0,
                        format: "",
                        status: "",
                        sort: "POPULARITY_DESC",
                        page: 1
                    )
                    return (try? await client.animeBrowse(filter: filter).items) ?? []
                }()

                let mainOutcome = await mainSearch
                let rawAnime = await animeSearch
                guard !Task.isCancelled, searchScopeKey == scopeKey, committedQuery == clean, activePivot == nil else { return }

                let fetchedAnime = await ViewingLimitCertificationResolver.shared.filterAnime(
                    rawAnime,
                    limit: viewing,
                    client: client
                )
                guard !Task.isCancelled, searchScopeKey == scopeKey, committedQuery == clean, activePivot == nil else { return }

                switch mainOutcome {
                case .success(let response):
                    if viewing.isRestricted {
                        let allowedMovies = await ViewingLimitCertificationResolver.shared.filterCards(
                            response.movies,
                            limit: viewing,
                            client: client
                        )
                        let allowedSeries = await ViewingLimitCertificationResolver.shared.filterCards(
                            response.series,
                            limit: viewing,
                            client: client
                        )
                        guard !Task.isCancelled, searchScopeKey == scopeKey, committedQuery == clean, activePivot == nil else { return }
                        results = SearchResponse(
                            movies: allowedMovies,
                            series: allowedSeries,
                            people: response.people
                        )
                        resultsQuery = clean
                    } else {
                        results = response
                        resultsQuery = clean
                    }
                    searchError = nil
                case .failure(let error):
                    if fetchedAnime.isEmpty && smartHits.isEmpty {
                        searchError = error.localizedDescription
                    } else {
                        results = SearchResponse(movies: [], series: [], people: [])
                        resultsQuery = clean
                        searchError = nil
                    }
                }
                animeResults = fetchedAnime
                animeResultsQuery = clean
                searchingPhaseB = false
                await prefetchSearchResultArtwork()
            }
        }
        .task(id: searchScopeKey) {
            await loadTrendingPicks()
        }
        .onAppear {
            syncSearchGlimmer(with: glimmerSyncTrigger)
        }
        .onChange(of: glimmerSyncTrigger) { _, next in
            syncSearchGlimmer(with: next)
        }
        .onDisappear {
            glimmerSettleTask?.cancel()
            glimmerSettleTask = nil
        }
    }

    private func syncSearchGlimmer(with trigger: GlimmerSyncTrigger) {
        if !trigger.hasActiveSearch {
            glimmerSettleTask?.cancel()
            glimmerSettleTask = nil
            glimmerPhase = .idle
            glimmerSearchStartDate = nil
            lastGlimmerKey = ""
            lastGlimmerDoneKey = ""
            glimmerStartedByJump = false
            previousTrimmedLength = trimmedQuery.count
            return
        }

        let keyChanged = trigger.key != lastGlimmerKey
        if keyChanged {
            glimmerSettleTask?.cancel()
            glimmerSettleTask = nil
            lastGlimmerKey = trigger.key
            glimmerSearchStartDate = Date()
            let delta = abs(trimmedQuery.count - previousTrimmedLength)
            glimmerStartedByJump = activePivot != nil || delta >= 3 || !excludedSignalIDs.isEmpty
            previousTrimmedLength = trimmedQuery.count
        }

        if trigger.isSmartActive {
            let alreadyDoneForKey = lastGlimmerDoneKey == trigger.key && (glimmerPhase == .settled || glimmerPhase == .idle)
            if alreadyDoneForKey && !keyChanged && !trigger.isWorking {
                return
            }
            if keyChanged || trigger.isWorking || glimmerPhase != .searching(semantic: true) {
                glimmerSettleTask?.cancel()
                glimmerSettleTask = nil
                glimmerPhase = .searching(semantic: true)
            }
            guard !trigger.isWorking else { return }

            if trigger.hasError || !trigger.hasResults {
                glimmerSettleTask?.cancel()
                glimmerSettleTask = nil
                lastGlimmerDoneKey = trigger.key
                glimmerPhase = .idle
                return
            }

            let targetPulseSeconds: TimeInterval = reduceMotion
                ? 0.24
                : (glimmerStartedByJump ? 0.44 : 0.52)
            let elapsed = Date().timeIntervalSince(glimmerSearchStartDate ?? Date())
            let remaining = max(0, targetPulseSeconds - elapsed)
            let targetKey = trigger.key

            glimmerSettleTask?.cancel()
            glimmerSettleTask = Task { @MainActor in
                if remaining > 0.01 {
                    try? await Task.sleep(for: .milliseconds(Int((remaining * 1000).rounded())))
                }
                guard !Task.isCancelled, lastGlimmerKey == targetKey else { return }
                let wasSearching: Bool = if case .searching = glimmerPhase { true } else { false }
                glimmerPhase = .settled
                if wasSearching && lastGlimmerDoneKey != targetKey {
                    lastGlimmerDoneKey = targetKey
                    doneRingNonce &+= 1
                }
                glimmerSettleTask = nil
            }
        } else {
            // Normal title searches stay completely idle — never flash the semantic glimmer bar.
            glimmerSettleTask?.cancel()
            glimmerSettleTask = nil
            lastGlimmerKey = ""
            lastGlimmerDoneKey = ""
            glimmerStartedByJump = false
            glimmerPhase = .idle
        }
    }

    private func clearPivotOnSearchCancel() {
        guard activePivot != nil else { return }
        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
            activePivot = nil
            excludedSignalIDs = []
            scope = .all
        }
    }

    // MARK: - Idle State (Recent + Vibe Prompts + Genres + Popular & Trending)

    @ViewBuilder
    private var idleContent: some View {
        if !model.recentSearches.isEmpty {
            VStack(alignment: .leading, spacing: PolarSpacing.xs) {
                PolarSectionHeader(PolarL10n.string("apple_browse.recent", defaultValue: "Recent")) {
                    Button(L10n.Common.clear) {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            model.clearRecentSearches()
                        }
                    }
                    .polarText(.meta)
                    .foregroundStyle(PolarColors.inkSecondary)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                    .buttonStyle(PolarPressStyle())
                }
                .padding(.horizontal, horizontalGutter)

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: PolarSpacing.xs) {
                        ForEach(model.recentSearches, id: \.self) { recent in
                            recentSearchChip(recent)
                        }
                    }
                    .padding(.horizontal, horizontalGutter)
                }
                .polarImmediateScrollTouches()
                .id(polarL10n.layoutDirection)
            }
        }

        // Vibe Prompts row (one-tap natural language discovery)
        VStack(alignment: .leading, spacing: PolarSpacing.xs) {
            PolarSectionHeader(PolarL10n.string("apple_browse.trySearchingByVibe", defaultValue: "Try Searching by Vibe"))
                .padding(.horizontal, horizontalGutter)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: PolarSpacing.xs) {
                    ForEach(SmartSearchHelpers.vibePrompts) { prompt in
                        PolarChip(prompt.label) {
                            activePivot = nil
                            forceLiteralQuery = nil
                            query = prompt.query
                        }
                    }
                }
                .padding(.horizontal, horizontalGutter)
            }
            .polarImmediateScrollTouches()
            .id(polarL10n.layoutDirection)
        }

        // Genres row pushing into Genre Section catalog view
        VStack(alignment: .leading, spacing: PolarSpacing.xs) {
            PolarSectionHeader(L10n.Browse.genres)
                .padding(.horizontal, horizontalGutter)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: PolarSpacing.xs) {
                    ForEach(Self.quickGenres, id: \.self) { genre in
                        let genreLabel = PolarCatalogL10n.genreLabel(genre)
                        NavigationLink(
                            value: CatalogDestination(
                                title: genreLabel,
                                contentType: "movie",
                                catalogId: "popular",
                                genre: genre
                            )
                        ) {
                            PolarChipTitleLabel(title: genreLabel)
                        }
                        .buttonStyle(PolarChipButtonStyle(selected: false))
                    }
                }
                .padding(.horizontal, horizontalGutter)
            }
            .polarImmediateScrollTouches()
            .id(polarL10n.layoutDirection)
        }

        // Popular & Trending 16:9 r10 rows
        let isTrendingLoading = loadingTrending && trendingPicks.isEmpty
        VStack(alignment: .leading, spacing: PolarSpacing.sm) {
            PolarSectionHeader(PolarL10n.string("apple_browse.popularAndTrending", defaultValue: "Popular & Trending"))
                .padding(.horizontal, horizontalGutter)

            Group {
                if isTrendingLoading {
                    Group {
                        if usesTwoColumnRows {
                            LazyVGrid(
                                columns: [GridItem(.flexible(), spacing: 20), GridItem(.flexible(), spacing: 20)],
                                spacing: 14
                            ) {
                                ForEach(0..<6, id: \.self) { idx in
                                    let base = idx * 3
                                    HStack(spacing: 14) {
                                        PolarSkeleton(cornerRadius: 0, staggerIndex: base)
                                            .frame(width: isRegularWidth ? 160 : 128, height: isRegularWidth ? 90 : 72)
                                        VStack(alignment: .leading, spacing: 6) {
                                            PolarSkeleton(cornerRadius: 0, staggerIndex: base + 1)
                                                .frame(width: 140, height: 15)
                                            PolarSkeleton(cornerRadius: 0, staggerIndex: base + 2)
                                                .frame(width: 84, height: 12)
                                        }
                                        Spacer()
                                    }
                                }
                            }
                            .padding(.horizontal, horizontalGutter)
                        } else {
                            VStack(spacing: 12) {
                                ForEach(0..<6, id: \.self) { idx in
                                    let base = idx * 3
                                    HStack(spacing: 14) {
                                        PolarSkeleton(cornerRadius: 0, staggerIndex: base)
                                            .frame(width: 128, height: 72)
                                        VStack(alignment: .leading, spacing: 6) {
                                            PolarSkeleton(cornerRadius: 0, staggerIndex: base + 1)
                                                .frame(width: 150, height: 15)
                                            PolarSkeleton(cornerRadius: 0, staggerIndex: base + 2)
                                                .frame(width: 84, height: 12)
                                        }
                                        Spacer()
                                    }
                                }
                            }
                            .padding(.horizontal, horizontalGutter)
                        }
                    }
                    .accessibilityHidden(true)
                    .transition(.opacity)
                } else if let trendingError, trendingPicks.isEmpty {
                    PolarErrorState(
                        title: PolarL10n.string("apple_browse.loadTrendingFailed", defaultValue: "Couldn't Load Trending"),
                        message: trendingError,
                        icon: "wifi.exclamationmark",
                        isRetrying: loadingTrending,
                        onRetry: {
                            Task { await loadTrendingPicks() }
                        },
                        compact: true
                    )
                    .padding(.horizontal, horizontalGutter)
                    .transition(.opacity)
                } else if trendingPicks.isEmpty {
                    Group {
                        if activeViewingLimit.isRestricted || trendingFilteredAllByLimit {
                            PolarNoticeCard(
                                icon: "hand.raised",
                                title: PolarL10n.string("apple_browse.viewingLimitActiveTitle", defaultValue: "Viewing Limit Active"),
                                message: PolarL10n.string(
                                    "apple_browse.viewingLimitHiddenMessage",
                                    defaultValue: "Some titles are hidden by this profile's viewing limit."
                                )
                            )
                            .padding(.horizontal, horizontalGutter)
                        } else {
                            PolarEmptyState(
                                icon: "sparkles.tv",
                                title: PolarL10n.string("apple_browse.nothingTrendingTitle", defaultValue: "Nothing Trending Yet"),
                                message: PolarL10n.string(
                                    "apple_browse.nothingTrendingMessage",
                                    defaultValue: "Check your connection or search for any show, movie, or anime above."
                                ),
                                compact: true,
                                actionTitle: PolarL10n.string("apple_browse.tryAgain", defaultValue: "Try Again"),
                                action: {
                                    Task { await loadTrendingPicks() }
                                }
                            )
                        }
                    }
                    .transition(.opacity)
                } else if usesTwoColumnRows {
                    LazyVGrid(
                        columns: [GridItem(.flexible(), spacing: 20), GridItem(.flexible(), spacing: 20)],
                        spacing: 14
                    ) {
                        ForEach(trendingPicks, id: \.id) { card in
                            trendingRow(card)
                        }
                    }
                    .padding(.horizontal, horizontalGutter)
                    .transition(.opacity)
                } else {
                    LazyVStack(spacing: 12) {
                        ForEach(trendingPicks, id: \.id) { card in
                            trendingRow(card)
                        }
                    }
                    .padding(.horizontal, horizontalGutter)
                    .transition(.opacity)
                }
            }
            .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: isTrendingLoading)
        }
    }

    private func recentSearchChip(_ recent: String) -> some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        return HStack(spacing: 0) {
            Button {
                activePivot = nil
                forceLiteralQuery = nil
                query = recent
            } label: {
                PolarChipTitleLabel(title: recent, systemImage: "clock")
                    .polarText(.chip)
                    .foregroundStyle(PolarColors.ink)
                    .padding(.leading, 15)
                    .padding(.trailing, 2)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PolarChipPressStyle())
            .hoverEffect(.highlight)
            .contextMenu {
                Button(role: .destructive) {
                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                        model.removeRecentSearch(recent)
                    }
                } label: {
                    Label(L10n.Common.remove, systemImage: "xmark")
                }
            }
            .accessibilityAction(named: L10n.Common.remove) {
                withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                    model.removeRecentSearch(recent)
                }
            }

            Button {
                withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                    model.removeRecentSearch(recent)
                }
            } label: {
                Image(systemName: "xmark")
                    .font(.polar(10, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PolarIconPressStyle())
            .hoverEffect(.highlight)
            .accessibilityLabel(
                PolarL10n.format("apple_browse.a11yRemoveRecentSearch", defaultValue: "Remove %1$@ from recent searches", recent)
            )
        }
        .frame(minHeight: 44)
        .background(PolarColors.ink.opacity(0.16), in: shape)
        .overlay(
            shape.strokeBorder(
                LinearGradient(
                    colors: [PolarColors.ink.opacity(0.16), .clear],
                    startPoint: .top,
                    endPoint: UnitPoint(x: 0.5, y: 0.35)
                ),
                lineWidth: 0.75
            )
        )
        .overlay(shape.strokeBorder(PolarColors.ink.opacity(0.13), lineWidth: 1))
    }

    private func trendingRow(_ card: Card) -> some View {
        let artURL = card.background ?? card.poster
        let thumbW: CGFloat = isRegularWidth ? 160 : 128
        let thumbH: CGFloat = isRegularWidth ? 90 : 72
        let subtitle: String = {
            let kindLabel = PolarCatalogL10n.mediaKindLabel(card.kind)
            if let year = card.releaseInfo, !year.isEmpty {
                return "\(kindLabel) · \(year)"
            }
            return kindLabel
        }()

        return HStack(spacing: 14) {
            TitleDrawerButton(
                card: card,
                imageURL: artURL,
                cornerRadius: PolarRadii.episodeStill,
                accessibilityLabel: trendingAccessibilityLabel(card),
                onOpen: { recordActiveSearchIfNeeded() }
            ) {
                HStack(spacing: 14) {
                    PolarImage(url: artURL, maxPixelSize: 360)
                        .frame(width: thumbW, height: thumbH)
                        .clipShape(RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
                                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                        )
                        .drawerArt(cornerRadius: PolarRadii.episodeStill)

                    VStack(alignment: .leading, spacing: 4) {
                        Text(card.name)
                            .polarText(.headline)
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                        Text(subtitle)
                            .polarText(.caption)
                            .foregroundStyle(PolarColors.inkSecondary)
                            .monospacedDigit()
                            .lineLimit(1)
                    }

                    Spacer(minLength: 4)
                }
                .contentShape(Rectangle())
            }

            Button {
                dismissKeyboard()
                Task { await quickPlay(card) }
            } label: {
                Group {
                    if quickPlayingId == card.id {
                        PolarSpinner(controlSize: .small)
                    } else {
                        Image(systemName: "play.circle")
                            .font(.polar(28, weight: .regular, relativeTo: .title2))
                            .foregroundStyle(PolarColors.ink.opacity(0.86))
                            .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                    }
                }
                .frame(width: 44, height: 44)
                .contentShape(Circle())
            }
            .buttonStyle(PolarIconPressStyle())
            .hoverEffect(.highlight)
            .disabled(quickPlayingId != nil)
            .accessibilityLabel(PolarL10n.format("apple_browse.a11yPlayTitle", defaultValue: "Play %1$@", card.name))
        }
        .contextMenu {
            CardContextMenu(
                card: card,
                model: model,
                onQuickPlay: { Task { await quickPlay(card) } },
                onAction: { recordActiveSearchIfNeeded() }
            )
        }
    }

    // MARK: - Search Results

    @ViewBuilder
    private var searchResultsContent: some View {
        // Inline typo correction ("Showing results for Attack on Titan")
        if let corrected = smartOutput?.correctedTitle, !corrected.isEmpty {
            HStack(spacing: 4) {
                Text(PolarL10n.string("apple_browse.showingResultsFor", defaultValue: "Showing results for"))
                    .polarText(.meta)
                    .foregroundStyle(PolarColors.inkSecondary)
                Button(corrected) {
                    activePivot = nil
                    forceLiteralQuery = nil
                    query = corrected
                }
                .font(.polar(14.5, weight: .semibold, relativeTo: .subheadline))
                .foregroundStyle(PolarColors.ink)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
                .buttonStyle(PolarPressStyle())
            }
            .padding(.horizontal, horizontalGutter)
        }

        // Optional literal title disambiguation ("Looking for the title \"Heist\"?")
        if !isForcedLiteral,
           let disambigLabel = smartOutput?.disambiguationLabel, !disambigLabel.isEmpty,
           let disambigQuery = smartOutput?.disambiguationQuery, !disambigQuery.isEmpty {
            Button {
                let target = SmartSearchHelpers.stripWrappingQuotes(disambigQuery)
                withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                    activePivot = nil
                    excludedSignalIDs = []
                    forceLiteralQuery = target.isEmpty ? cleanTrimmedQuery : target
                    if !target.isEmpty && target.caseInsensitiveCompare(cleanTrimmedQuery) != .orderedSame {
                        query = target
                    }
                }
            } label: {
                HStack(spacing: 6) {
                    Text(disambigLabel)
                        .polarText(.meta)
                        .foregroundStyle(PolarColors.ink)
                    Image(systemName: "arrow.forward")
                        .font(.polar(12, weight: .semibold, relativeTo: .caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                .frame(minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(PolarPressStyle())
            .padding(.horizontal, horizontalGutter)
        }

        // Interactive Rust-authoritative intent signal chips + 1-tap contextual refiners
        if !activeSignals.isEmpty || activePivot != nil || !quickRefiners.isEmpty {
            intentSignalsStrip
        }

        // Query relaxations whenever hit count is < 6 (not only at 0 hits!)
        let hasAny = hasAnySearchResults
        if hasAny && !searching && !activeRelaxations.isEmpty && topInterleaved.count < 6 {
            relaxationStrip(showLeadLabel: true)
        }

        // Unified PolarChip scope filter bar with live result counts ("All (24)", "Movies (12)", "Shows (8)", "Anime (4)", "People (3)")
        if availableScopes.count > 2 {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: PolarSpacing.xs) {
                    ForEach(availableScopes, id: \.self) { entry in
                        let selected = effectiveScope == entry
                        let count = scopeCount(for: entry)
                        PolarChip(selected: selected) {
                            withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                scope = entry
                            }
                        } label: {
                            HStack(spacing: 5) {
                                Text(entry.label)
                                    .lineLimit(1)
                                if count > 0 {
                                    Text("(\(PolarL10n.shared.formatNumber(count)))")
                                        .foregroundStyle(selected ? PolarColors.ink : PolarColors.inkSecondary)
                                        .monospacedDigit()
                                }
                            }
                        }
                    }
                }
                .padding(.horizontal, horizontalGutter)
            }
            .polarImmediateScrollTouches()
            .id(polarL10n.layoutDirection)
            .sensoryFeedback(.selection, trigger: scope)
        }

        let isSearchLoading = searching && topInterleaved.isEmpty && filteredAnime.isEmpty && filteredPeople.isEmpty
        Group {
            if let searchError, topInterleaved.isEmpty && filteredAnime.isEmpty && filteredPeople.isEmpty {
                PolarErrorState(
                    title: PolarL10n.string("apple_browse.searchUnavailable", defaultValue: "Search Unavailable"),
                    message: searchError,
                    icon: "wifi.exclamationmark",
                    isRetrying: searching,
                    onRetry: {
                        retryNonce += 1
                    }
                )
                .padding(.top, 28)
                .transition(.opacity)
            } else if isSearchLoading {
                searchSkeletonView
                    .transition(.opacity)
            } else {
                Group {
                    if !hasAny && !searching {
                        emptyResultsView
                    } else {
                        VStack(alignment: .leading, spacing: PolarSpacing.lg) {
                            switch effectiveScope {
                            case .all:
                                if !filteredPeople.isEmpty && smartOutput?.intentKind == "person" {
                                    peopleSection(filteredPeople)
                                }
                                if !topInterleaved.isEmpty {
                                    let topTitle = activePivot?.anchorTitle.map {
                                        PolarL10n.format("apple_browse.similarTo", defaultValue: "Similar to %1$@", $0)
                                    } ?? PolarL10n.string("apple_browse.topResults", defaultValue: "Top Results")
                                    if isSemanticMode {
                                        semanticGridSection(topTitle, cards: topInterleaved)
                                    } else {
                                        let singleScopeAction: (() -> Void)? = {
                                            guard activeTitleCategoryCount == 1, topInterleaved.count > 6 else { return nil }
                                            if !filteredSeries.isEmpty { return { scope = .series } }
                                            if !filteredMovies.isEmpty { return { scope = .movies } }
                                            if !filteredAnime.isEmpty { return { scope = .anime } }
                                            return nil
                                        }()
                                        horizontalCardShelf(topTitle, cards: topInterleaved, count: nil, onSeeAll: singleScopeAction)
                                    }
                                }
                                if !isSemanticMode && activeTitleCategoryCount >= 2 {
                                    if !filteredSeries.isEmpty {
                                        horizontalCardShelf(
                                            PolarL10n.string("apple_browse.shows", defaultValue: "Shows"),
                                            cards: filteredSeries,
                                            count: filteredSeries.count,
                                            onSeeAll: filteredSeries.count > 6 ? { scope = .series } : nil
                                        )
                                    }
                                    if !filteredMovies.isEmpty {
                                        horizontalCardShelf(
                                            L10n.Nav.movies,
                                            cards: filteredMovies,
                                            count: filteredMovies.count,
                                            onSeeAll: filteredMovies.count > 6 ? { scope = .movies } : nil
                                        )
                                    }
                                    if !filteredAnime.isEmpty {
                                        animeShelf(
                                            title: L10n.Nav.anime,
                                            items: filteredAnime,
                                            onSeeAll: filteredAnime.count > 6 ? { scope = .anime } : nil
                                        )
                                    }
                                }
                                if !filteredPeople.isEmpty && smartOutput?.intentKind != "person" {
                                    peopleSection(filteredPeople)
                                }
                                let neighbors = deduplicatedNeighbors
                                if !neighbors.isEmpty,
                                   let anchorTitle = smartOutput?.anchorTitle ?? smartOutput?.correctedTitle {
                                    let anchorId = smartOutput?.anchorId
                                    horizontalCardShelf(
                                        PolarL10n.format("apple_browse.moreLikeTitle", defaultValue: "More Like %1$@", anchorTitle),
                                        cards: neighbors,
                                        count: nil,
                                        onSeeAll: anchorId.map { aid in
                                            {
                                                activePivot = SmartPivotInput(anchorId: aid, anchorTitle: anchorTitle, modifier: "")
                                                forceLiteralQuery = nil
                                                query = ""
                                            }
                                        }
                                    )
                                }

                            case .movies:
                                gridCardSection(L10n.Nav.movies, cards: filteredMovies)

                            case .series:
                                gridCardSection(PolarL10n.string("apple_browse.shows", defaultValue: "Shows"), cards: filteredSeries)

                            case .anime:
                                animeGridSection(L10n.Nav.anime, items: filteredAnime)

                            case .people:
                                peopleGridSection(filteredPeople)
                            }
                        }
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: isSearchLoading)
    }

    @ViewBuilder
    private var intentSignalsStrip: some View {
        let chipsRow = HStack(spacing: PolarSpacing.xs) {
            if let pivot = activePivot, !activeSignals.contains(where: { $0.kind == "pivot" }) {
                signalChip(
                    label: PolarL10n.format(
                        "apple_browse.pivotLikeLabel",
                        defaultValue: "Like: %1$@",
                        pivot.anchorTitle ?? PolarL10n.string("apple_browse.fallbackTitle", defaultValue: "Title")
                    ),
                    kind: "pivot",
                    removable: true
                ) {
                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                        activePivot = nil
                    }
                }
            }
            ForEach(activeSignals, id: \.id) { sig in
                signalChip(
                    label: sig.label,
                    kind: sig.kind,
                    removable: sig.removable
                ) {
                    guard sig.removable else { return }
                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                        if sig.id.hasPrefix("pivot:"), activePivot != nil {
                            activePivot = nil
                        } else if !excludedSignalIDs.contains(sig.id) {
                            excludedSignalIDs.append(sig.id)
                        }
                    }
                }
            }
            ForEach(quickRefiners) { refiner in
                PolarChip(refiner.label) {
                    query = SmartSearchHelpers.appendQueryToken(cleanTrimmedQuery, token: refiner.append)
                }
            }
        }

        if isSemanticStripActive {
            let cornerRadius: CGFloat = 15
            let containerShape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            ScrollView(.horizontal, showsIndicators: false) {
                chipsRow
                    .padding(5)
            }
            .polarImmediateScrollTouches()
            .id(polarL10n.layoutDirection)
            .background(PolarColors.fill1, in: containerShape)
            .clipShape(containerShape)
            .overlay(
                containerShape
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                    .allowsHitTesting(false)
            )
            .padding(.horizontal, horizontalGutter)
        } else {
            ScrollView(.horizontal, showsIndicators: false) {
                chipsRow
                    .padding(.horizontal, horizontalGutter)
            }
            .polarImmediateScrollTouches()
            .id(polarL10n.layoutDirection)
        }
    }

    private func signalChip(label: String, kind: String, removable: Bool, action: @escaping () -> Void) -> some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let fill: Color = switch kind {
        case "exclude":
            PolarColors.danger.opacity(0.14)
        case "tone", "pivot":
            accent.opacity(0.18)
        default:
            PolarColors.ink.opacity(0.14)
        }
        let border: Color = switch kind {
        case "exclude":
            PolarColors.danger.opacity(0.42)
        case "tone", "pivot":
            accent.opacity(0.50)
        default:
            PolarColors.ink.opacity(0.16)
        }

        return Button(action: action) {
            HStack(spacing: 6) {
                Text(label)
                    .polarText(.chip)
                    .lineLimit(1)
                if removable {
                    Image(systemName: "xmark")
                        .font(.polar(10, weight: .bold, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }
            .foregroundStyle(PolarColors.ink)
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            .background(fill, in: shape)
            .overlay(shape.strokeBorder(border, lineWidth: 1))
            .contentShape(shape)
        }
        .buttonStyle(PolarChipPressStyle())
        .disabled(!removable)
        .accessibilityLabel(
            removable
                ? PolarL10n.format("apple_browse.a11yRemoveFilter", defaultValue: "Remove %1$@ filter", label)
                : label
        )
    }

    private func relaxationStrip(showLeadLabel: Bool) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: PolarSpacing.xs) {
                if showLeadLabel {
                    Text(PolarL10n.string("apple_browse.broadenSearch", defaultValue: "Broaden search"))
                        .polarText(.caption)
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                ForEach(activeRelaxations, id: \.dropSignalId) { rel in
                    let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
                    Button {
                        applyRelaxation(rel.dropSignalId)
                    } label: {
                        Text(rel.label)
                            .polarText(.chip)
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                            .padding(.horizontal, 14)
                            .frame(minHeight: 44)
                            .background(PolarColors.surfaceElevated, in: shape)
                            .overlay(shape.strokeBorder(accent.opacity(0.45), lineWidth: 1))
                            .contentShape(shape)
                    }
                    .buttonStyle(PolarChipPressStyle())
                }
            }
            .padding(.horizontal, horizontalGutter)
        }
        .polarImmediateScrollTouches()
        .id(polarL10n.layoutDirection)
    }

    private func applyRelaxation(_ dropSignalId: String) {
        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
            if dropSignalId.hasPrefix("pivot:"), activePivot != nil {
                activePivot = nil
            } else if !excludedSignalIDs.contains(dropSignalId) {
                excludedSignalIDs.append(dropSignalId)
            }
        }
    }

    private var emptyResultsView: some View {
        let displayQuery = cleanTrimmedQuery.isEmpty ? (activePivot?.anchorTitle ?? "") : cleanTrimmedQuery
        let emptyMessage: String = {
            if !activeRelaxations.isEmpty {
                return PolarL10n.string("apple_browse.emptySearchRelax", defaultValue: "Try relaxing a constraint below.")
            }
            if !activeSignals.isEmpty || activePivot != nil {
                return PolarL10n.string(
                    "apple_browse.emptySearchBroaden",
                    defaultValue: "Tap a filter chip above to broaden your search."
                )
            }
            return PolarL10n.string(
                "apple_browse.emptySearchFallback",
                defaultValue: "Try searching for another title, mood, or plot description."
            )
        }()

        return VStack(spacing: PolarSpacing.lg) {
            PolarEmptyState(
                icon: "magnifyingglass",
                title: displayQuery.isEmpty ? L10n.Browse.noResults : L10n.Browse.noResultsFor(query: displayQuery),
                message: emptyMessage,
                compact: true
            )
            .padding(.top, 12)

            if activeViewingLimit.isRestricted {
                PolarNoticeCard(
                    icon: "hand.raised",
                    title: PolarL10n.string("apple_browse.viewingLimitActiveTitle", defaultValue: "Viewing Limit Active"),
                    message: PolarL10n.string(
                        "apple_browse.viewingLimitMayBeHiddenMessage",
                        defaultValue: "Some titles may be hidden by this profile's viewing limit."
                    )
                )
                .padding(.horizontal, horizontalGutter)
            }

            if !activeRelaxations.isEmpty {
                relaxationStrip(showLeadLabel: false)
            }

            if !trendingPicks.isEmpty {
                horizontalCardShelf(
                    PolarL10n.string("apple_browse.trendingRightNow", defaultValue: "Trending Right Now"),
                    cards: trendingPicks,
                    count: nil,
                    onSeeAll: nil
                )
            }
        }
    }

    private func semanticGridSection(_ title: String, cards: [Card]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(title, count: cards.count)
                .padding(.horizontal, horizontalGutter)

            LazyVGrid(columns: columns, spacing: 14) {
                ForEach(cards, id: \.id) { rawCard in
                    let anime = animeById[rawCard.id]
                    let card = anime.map(formattedAnimeCard) ?? rawCard
                    let hit = hitById[card.id]
                    let metaSub = SmartSearchHelpers.metaSubtitle(for: hit, card: card)
                    let tags = hit.map { SmartSearchHelpers.reasons(for: $0, limit: 2) } ?? []
                    let showInlineRating = cardStyle.ratingsShown && !cardStyle.ratingOnPoster && !(card.rating ?? "").isEmpty
                    let artURL = anime.map { $0.poster ?? $0.posterFallback ?? $0.background } ?? (card.poster ?? card.background)

                    TitleDrawerButton(
                        card: card,
                        anime: anime,
                        imageURL: artURL,
                        cornerRadius: PolarRadii.poster,
                        onOpen: { recordActiveSearchIfNeeded() }
                    ) {
                        VStack(alignment: .leading, spacing: 4) {
                            PosterCard(
                                card: card,
                                isSaved: model.isSaved(card.id),
                                showCaption: false,
                                fallbackPosterURL: anime?.posterFallback,
                                logoURL: anime?.logo ?? card.logo,
                                overlayTitleOnTextlessArt: false
                            )

                            VStack(alignment: .leading, spacing: 2) {
                                Text(card.name)
                                    .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                    .foregroundStyle(PolarColors.ink)
                                    .lineLimit(1)

                                if !metaSub.isEmpty || showInlineRating {
                                    HStack(spacing: 6) {
                                        if !metaSub.isEmpty {
                                            Text(metaSub)
                                                .font(.polar(11, weight: .regular, relativeTo: .caption2).monospacedDigit())
                                                .foregroundStyle(PolarColors.inkSecondary)
                                                .lineLimit(1)
                                        }
                                        if showInlineRating, let rating = card.rating {
                                            PolarInlineRating(rating: rating)
                                        }
                                    }
                                }

                                if !tags.isEmpty {
                                    Text(tags.joined(separator: " · "))
                                        .font(.polar(10.5, weight: .medium, relativeTo: .caption2))
                                        .foregroundStyle(PolarColors.inkTertiary)
                                        .lineLimit(1)
                                }
                            }
                            .accessibilityHidden(true)
                        }
                    }
                    .accessibilityValue(tags.isEmpty ? "" : tags.joined(separator: ", "))
                    .contextMenu {
                        CardContextMenu(
                            card: card,
                            model: model,
                            onQuickPlay: { Task { await quickPlay(card) } },
                            anime: anime,
                            onAction: { recordActiveSearchIfNeeded() }
                        )
                    }
                }
            }
            .padding(.horizontal, horizontalGutter)
        }
    }

    private var searchSkeletonView: some View {
        VStack(alignment: .leading, spacing: 20) {
            ForEach(0..<2, id: \.self) { shelfIndex in
                let shelfBase = shelfIndex * 6
                VStack(alignment: .leading, spacing: 10) {
                    PolarSkeleton(cornerRadius: 0, staggerIndex: shelfBase)
                        .frame(width: 110, height: 20)
                        .padding(.horizontal, horizontalGutter)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: shelfSpacing) {
                            ForEach(0..<5, id: \.self) { cardIndex in
                                VStack(alignment: .leading, spacing: 6) {
                                    PolarSkeleton(cornerRadius: 0, staggerIndex: shelfBase + 1 + cardIndex)
                                        .frame(width: shelfPosterWidth, height: shelfPosterWidth * 1.5)
                                    if cardStyle.showTitles {
                                        PolarSkeleton(cornerRadius: 0, staggerIndex: shelfBase + 1 + cardIndex)
                                            .frame(width: shelfPosterWidth * 0.78, height: 11)
                                    }
                                }
                            }
                        }
                        .padding(.horizontal, horizontalGutter)
                    }
                    .scrollDisabled(true)
                    .id(polarL10n.layoutDirection)
                }
            }
        }
        .accessibilityHidden(true)
    }

    private func posterResultButton(for rawCard: Card, shelfWidth: CGFloat? = nil) -> some View {
        let anime = animeById[rawCard.id]
        let card = anime.map(formattedAnimeCard) ?? rawCard
        let artURL = anime.map { $0.poster ?? $0.posterFallback ?? $0.background } ?? (card.poster ?? card.background)

        return TitleDrawerButton(
            card: card,
            anime: anime,
            imageURL: artURL,
            cornerRadius: PolarRadii.poster,
            onOpen: { recordActiveSearchIfNeeded() }
        ) {
            Group {
                if let shelfWidth {
                    PosterCard(
                        card: card,
                        isSaved: model.isSaved(card.id),
                        fallbackPosterURL: anime?.posterFallback,
                        logoURL: anime?.logo ?? card.logo,
                        overlayTitleOnTextlessArt: anime != nil
                    )
                    .frame(width: shelfWidth)
                } else {
                    PosterCard(
                        card: card,
                        isSaved: model.isSaved(card.id),
                        fallbackPosterURL: anime?.posterFallback,
                        logoURL: anime?.logo ?? card.logo,
                        overlayTitleOnTextlessArt: anime != nil
                    )
                }
            }
        }
        .contextMenu {
            CardContextMenu(
                card: card,
                model: model,
                onQuickPlay: { Task { await quickPlay(card) } },
                anime: anime,
                onAction: { recordActiveSearchIfNeeded() }
            )
        }
    }

    private func animeResultButton(for item: AnimeCard, shelfWidth: CGFloat? = nil) -> some View {
        let displayCard = formattedAnimeCard(item)
        let artURL = item.poster ?? item.posterFallback ?? item.background

        return TitleDrawerButton(
            card: displayCard,
            anime: item,
            imageURL: artURL,
            cornerRadius: PolarRadii.poster,
            onOpen: { recordActiveSearchIfNeeded() }
        ) {
            Group {
                if let shelfWidth {
                    PosterCard(
                        card: displayCard,
                        isSaved: model.isSaved(item.id),
                        fallbackPosterURL: item.posterFallback,
                        logoURL: item.logo,
                        overlayTitleOnTextlessArt: true
                    )
                    .frame(width: shelfWidth)
                } else {
                    PosterCard(
                        card: displayCard,
                        isSaved: model.isSaved(item.id),
                        fallbackPosterURL: item.posterFallback,
                        logoURL: item.logo,
                        overlayTitleOnTextlessArt: true
                    )
                }
            }
        }
        .contextMenu {
            CardContextMenu(
                card: displayCard,
                model: model,
                onQuickPlay: { Task { await quickPlay(displayCard) } },
                anime: item,
                onAction: { recordActiveSearchIfNeeded() }
            )
        }
    }

    private func horizontalCardShelf(_ title: String, cards: [Card], count: Int?, onSeeAll: (() -> Void)?) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(
                title,
                count: count,
                onSeeAll: onSeeAll.map { action in
                    {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) { action() }
                    }
                }
            )
            .padding(.horizontal, horizontalGutter)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: shelfSpacing) {
                    ForEach(cards, id: \.id) { card in
                        posterResultButton(for: card, shelfWidth: shelfPosterWidth)
                    }
                }
                .padding(.horizontal, horizontalGutter)
            }
            .polarImmediateScrollTouches()
            .id(polarL10n.layoutDirection)
        }
    }

    private func gridCardSection(_ title: String, cards: [Card]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(title, count: cards.count)
                .padding(.horizontal, horizontalGutter)

            LazyVGrid(columns: columns, spacing: isRegularWidth ? 16 : 12) {
                ForEach(cards, id: \.id) { card in
                    posterResultButton(for: card)
                }
            }
            .padding(.horizontal, horizontalGutter)
        }
    }

    private func animeShelf(title: String, items: [AnimeCard], onSeeAll: (() -> Void)?) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(
                title,
                count: items.count,
                onSeeAll: onSeeAll.map { action in
                    {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) { action() }
                    }
                }
            )
            .padding(.horizontal, horizontalGutter)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: shelfSpacing) {
                    ForEach(items, id: \.id) { item in
                        animeResultButton(for: item, shelfWidth: shelfPosterWidth)
                    }
                }
                .padding(.horizontal, horizontalGutter)
            }
            .polarImmediateScrollTouches()
            .id(polarL10n.layoutDirection)
        }
    }

    private func animeGridSection(_ title: String, items: [AnimeCard]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(title, count: items.count)
                .padding(.horizontal, horizontalGutter)

            LazyVGrid(columns: columns, spacing: isRegularWidth ? 16 : 12) {
                ForEach(items, id: \.id) { item in
                    animeResultButton(for: item)
                }
            }
            .padding(.horizontal, horizontalGutter)
        }
    }

    private func peopleSection(_ people: [PersonResult]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(
                PolarL10n.string("apple_browse.people", defaultValue: "People"),
                count: people.count,
                onSeeAll: people.count > 6 ? {
                    withAnimation(reduceMotion ? nil : PolarMotion.quick) { scope = .people }
                } : nil
            )
            .padding(.horizontal, horizontalGutter)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: PolarSpacing.md) {
                    ForEach(people, id: \.id) { person in
                        personCard(person)
                    }
                }
                .padding(.horizontal, horizontalGutter)
            }
            .polarImmediateScrollTouches()
            .id(polarL10n.layoutDirection)
        }
    }

    private func peopleGridSection(_ people: [PersonResult]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(PolarL10n.string("apple_browse.people", defaultValue: "People"), count: people.count)
                .padding(.horizontal, horizontalGutter)

            LazyVGrid(columns: peopleGridColumns, spacing: 16) {
                ForEach(people, id: \.id) { person in
                    personCard(person)
                }
            }
            .padding(.horizontal, horizontalGutter)
        }
    }

    private func personCard(_ person: PersonResult) -> some View {
        let avatarSize: CGFloat = isRegularWidth ? 86 : 74
        let labelWidth: CGFloat = isRegularWidth ? 98 : 84

        return Button {
            dismissKeyboard()
            if !cleanTrimmedQuery.isEmpty { model.recordSearch(cleanTrimmedQuery) }
            selectedPerson = SelectedPersonItem(person: person)
        } label: {
            VStack(spacing: 6) {
                TopAlignedPortraitAvatar(
                    url: person.photo,
                    name: person.name,
                    size: avatarSize,
                    borderWidth: 0.75,
                    maxPixelSize: 220
                )

                Text(person.name)
                    .font(.polar(12, weight: .semibold, relativeTo: .caption))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(2)
                    .multilineTextAlignment(.center)
                    .frame(width: labelWidth)

                if let role = person.knownFor, !role.isEmpty {
                    Text(role)
                        .font(.polar(11, weight: .regular, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                        .frame(width: labelWidth)
                }
            }
        }
        .buttonStyle(PosterPressStyle())
        .hoverEffect(.highlight)
        .accessibilityLabel(person.knownFor.map { "\(person.name), \($0)" } ?? person.name)
        .accessibilityHint(
            PolarL10n.format(
                "apple_browse.a11yPersonCardHint",
                defaultValue: "Opens filmography and biography for %1$@",
                person.name
            )
        )
    }

    private func trendingAccessibilityLabel(_ card: Card) -> String {
        var parts = [card.name]
        parts.append(PolarCatalogL10n.mediaKindLabel(card.kind))
        if let year = card.releaseInfo, !year.isEmpty { parts.append(year) }
        if cardStyle.ratingsShown, let rating = card.rating, !rating.isEmpty {
            parts.append(PolarL10n.format("apple_browse.a11yRated", defaultValue: "Rated %1$@", rating))
        }
        if model.isSaved(card.id) {
            parts.append(L10n.Detail.inLibrary)
        }
        return parts.joined(separator: ", ")
    }

    private func dismissKeyboard() {
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }

    private func recordActiveSearchIfNeeded() {
        guard hasActiveSearch, !cleanTrimmedQuery.isEmpty else { return }
        model.recordSearch(cleanTrimmedQuery)
    }

    private func resetScopedSearchStateIfNeeded(for scopeKey: String) {
        guard loadedScopeKey != scopeKey else { return }
        loadedScopeKey = scopeKey
        committedQuery = ""
        results = nil
        resultsQuery = ""
        smartOutput = nil
        hydratedById = [:]
        animeResults = []
        animeResultsQuery = ""
        searchError = nil
        trendingPicks = []
        trendingError = nil
        trendingFilteredAllByLimit = false
        if activePivot != nil {
            activePivot = nil
            excludedSignalIDs = []
        }
    }

    private func quickPlay(_ card: Card) async {
        recordActiveSearchIfNeeded()
        guard quickPlayingId == nil else { return }
        quickPlayingId = card.id
        defer { quickPlayingId = nil }
        quickPlayRequest = await polarQuickPlayRequest(for: card, model: model)
    }

    private func loadTrendingPicks() async {
        let scopeKey = searchScopeKey
        resetScopedSearchStateIfNeeded(for: scopeKey)
        guard let client = model.client else {
            loadingTrending = false
            return
        }
        let viewing = activeViewingLimit
        loadingTrending = trendingPicks.isEmpty
        trendingError = nil
        trendingFilteredAllByLimit = false

        async let seriesOutcome: Result<[Card], Error> = {
            do { return .success(try await client.catalog(kind: "series", id: "trending", skip: 0, genre: nil)) }
            catch { return .failure(error) }
        }()
        async let movieOutcome: Result<[Card], Error> = {
            do { return .success(try await client.catalog(kind: "movie", id: "trending", skip: 0, genre: nil)) }
            catch { return .failure(error) }
        }()

        let sRes = await seriesOutcome
        let mRes = await movieOutcome
        guard !Task.isCancelled, searchScopeKey == scopeKey else { return }

        var rawSeries: [Card] = []
        var rawMovies: [Card] = []
        var errors: [Error] = []

        switch sRes {
        case .success(let items): rawSeries = items
        case .failure(let err): errors.append(err)
        }
        switch mRes {
        case .success(let items): rawMovies = items
        case .failure(let err): errors.append(err)
        }

        // Both trending feeds failed -> surface real PolarErrorState (never silent blank).
        if errors.count == 2 {
            if trendingPicks.isEmpty {
                trendingError = errors.first?.localizedDescription
                    ?? PolarL10n.string("apple_browse.loadTrendingMessage", defaultValue: "Unable to load trending titles.")
            }
            loadingTrending = false
            return
        }

        let sRaw = rawSeries.filter { $0.background != nil || $0.poster != nil }
        let mRaw = rawMovies.filter { $0.background != nil || $0.poster != nil }
        let rawCount = sRaw.count + mRaw.count

        let sFiltered = await ViewingLimitCertificationResolver.shared.filterCards(sRaw, limit: viewing, client: client)
        let mFiltered = await ViewingLimitCertificationResolver.shared.filterCards(mRaw, limit: viewing, client: client)
        guard !Task.isCancelled, searchScopeKey == scopeKey else { return }

        let sArr = Array(sFiltered.prefix(6))
        let mArr = Array(mFiltered.prefix(6))
        var out: [Card] = []
        var seen = Set<String>()
        for i in 0..<max(sArr.count, mArr.count) {
            if i < sArr.count, seen.insert(sArr[i].id).inserted { out.append(sArr[i]) }
            if i < mArr.count, seen.insert(mArr[i].id).inserted { out.append(mArr[i]) }
        }

        trendingPicks = out
        trendingError = nil
        trendingFilteredAllByLimit = viewing.isRestricted && rawCount > 0 && out.isEmpty
        loadingTrending = false

        let trendingURLs = out.compactMap { $0.background ?? $0.poster }.filter { !$0.isEmpty }
        if !trendingURLs.isEmpty {
            await ImagePipeline.shared.prefetch(urls: trendingURLs, maxPixelSize: 480)
        }
    }

    private func prefetchSearchResultArtwork() async {
        var posterURLs: [String] = []
        posterURLs.reserveCapacity(24)
        var seen = Set<String>()
        func addPoster(_ url: String?) {
            guard let url, !url.isEmpty, posterURLs.count < 24, seen.insert(url).inserted else { return }
            posterURLs.append(url)
        }
        for card in topInterleaved.prefix(16) {
            if let anime = animeById[card.id] {
                addPoster(anime.poster ?? anime.posterFallback ?? anime.background)
            } else {
                addPoster(card.poster ?? card.background)
            }
        }
        for item in filteredAnime.prefix(8) {
            addPoster(item.poster ?? item.posterFallback ?? item.background)
        }
        if !posterURLs.isEmpty {
            await ImagePipeline.shared.prefetch(urls: posterURLs, maxPixelSize: 480)
        }
        let peopleURLs = filteredPeople.prefix(10).compactMap(\.photo).filter { !$0.isEmpty }
        if !peopleURLs.isEmpty {
            await ImagePipeline.shared.prefetch(urls: peopleURLs, maxPixelSize: 320)
        }
    }
}

/// Observes SwiftUI's `@Environment(\.isSearching)` inside the `.searchable` hierarchy so tapping Cancel
/// reliably clears pivot state across iOS 17–26 and `Tab(role: .search)`.
private struct SearchCancelObserver: View {
    @Environment(\.isSearching) private var isSearching
    let onCancel: () -> Void

    var body: some View {
        Color.clear
            .frame(width: 0, height: 0)
            .onChange(of: isSearching) { wasSearching, nowSearching in
                if wasSearching && !nowSearching {
                    onCancel()
                }
            }
    }
}

// MARK: - Smart Search Glimmer (`dk-search-beam` & `dk-search-done-ring` parity)

private enum SmartSearchGlimmerMath {
    static let glideDuration: TimeInterval = 1.25
    static let beamFadeInDuration: TimeInterval = 0.15
    static let beamFadeOutDuration: TimeInterval = 0.36
    static let doneDuration: TimeInterval = 0.96
    static let doneDurationReduced: TimeInterval = 0.65

    /// Solves a 1D CSS `cubic-bezier(x1, y1, x2, y2)` easing curve cleanly with monotonic bisection.
    static func cubicBezier(_ t: Double, _ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double) -> Double {
        if t <= 0 { return 0 }
        if t >= 1 { return 1 }
        var lo = 0.0
        var hi = 1.0
        var s = t
        for _ in 0..<12 {
            s = 0.5 * (lo + hi)
            let bx = bezierCoordinate(s, x1, x2)
            if bx < t {
                lo = s
            } else {
                hi = s
            }
        }
        return bezierCoordinate(s, y1, y2)
    }

    private static func bezierCoordinate(_ s: Double, _ p1: Double, _ p2: Double) -> Double {
        let inv = 1.0 - s
        return (3.0 * inv * inv * s * p1) + (3.0 * inv * s * s * p2) + (s * s * s)
    }

    /// Alternating `1.25s` glide (`cubic-bezier(0.45, 0.05, 0.55, 0.95)`) matching `dk-beam-glide`.
    static func beamGlide(elapsed: TimeInterval) -> Double {
        let cycles = max(0, elapsed) / glideDuration
        let segment = Int(floor(cycles))
        let frac = cycles - floor(cycles)
        let directed = segment.isMultiple(of: 2) ? frac : (1.0 - frac)
        return cubicBezier(directed, 0.45, 0.05, 0.55, 0.95)
    }

    /// Quiet stationary breathing multiplier (`0.55 ... 1.0`) for Reduce Motion.
    static func reducedPulse(elapsed: TimeInterval) -> Double {
        let wave = 0.5 - 0.5 * cos(max(0, elapsed) * 2.0 * .pi / 1.8)
        return 0.55 + 0.45 * wave
    }

    /// Smooth `0 -> 1 -> 0` opacity envelope matching `dk-ring-complete` (`14%` peak, `70%` hold, clean dissolve).
    static func doneOpacityEnvelope(progress t: Double) -> Double {
        if t <= 0 || t >= 1 { return 0 }
        if t < 0.14 {
            return cubicBezier(t / 0.14, 0.22, 1.0, 0.36, 1.0)
        }
        if t < 0.70 {
            let hold = (t - 0.14) / 0.56
            return 1.0 - (0.04 * hold)
        }
        let fade = (t - 0.70) / 0.30
        let smooth = fade * fade * (3.0 - 2.0 * fade)
        return 0.96 * (1.0 - smooth)
    }
}

private struct SmartSearchSpectrum {
    let cool: Color
    let mid: Color
    let warm: Color

    /// Resolves the subtle 3-stop spectrum (`cool -> mid -> warm`) from Polarity's accent spectrum
    /// harmonized with `@Environment(\.polarAccent)`.
    static func resolve(accent: Color, accentHex: String) -> SmartSearchSpectrum {
        let normalizedHex = accentHex.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
        let stops = PolarColors.accentSpectrum(forHex: normalizedHex)
        guard stops.count >= 3 else {
            return SmartSearchSpectrum(cool: accent, mid: accent, warm: accent)
        }
        if normalizedHex == PolarColors.defaultAccentHex {
            // Subtle cool-blue -> indigo -> warm orchid-rose luminance for Polarity's default accent.
            let subtleWarmRose = Color(red: 0.84, green: 0.46, blue: 0.78)
            return SmartSearchSpectrum(
                cool: stops[0],
                mid: blend(stops[1], with: accent, ratio: 0.35),
                warm: blend(stops[2], with: subtleWarmRose, ratio: 0.28)
            )
        }
        return SmartSearchSpectrum(
            cool: stops[0],
            mid: blend(stops[1], with: accent, ratio: 0.40),
            warm: stops[2]
        )
    }

    private static func blend(_ a: Color, with b: Color, ratio: CGFloat) -> Color {
        let t = max(0, min(1, ratio))
        var ar: CGFloat = 0, ag: CGFloat = 0, ab: CGFloat = 0, aa: CGFloat = 0
        var br: CGFloat = 0, bg: CGFloat = 0, bb: CGFloat = 0, ba: CGFloat = 0
        guard UIColor(a).getRed(&ar, green: &ag, blue: &ab, alpha: &aa),
              UIColor(b).getRed(&br, green: &bg, blue: &bb, alpha: &ba) else {
            return a
        }
        return Color(
            red: Double(ar + (br - ar) * t),
            green: Double(ag + (bg - ag) * t),
            blue: Double(ab + (bb - ab) * t),
            opacity: Double(aa + (ba - aa) * t)
        )
    }
}

/// Shared envelope state for smooth beam fade-in/fade-out and one-shot completion sweeps
/// so `TimelineView(.animation)` unmounts cleanly with zero idle CPU once animations finish.
private struct SmartSearchGlimmerEnvelope {
    var beamMotionOriginDate: Date?
    var beamFadeInStartDate: Date?
    var beamFadeInInitialAlpha: Double = 0
    var beamFadeOutStartDate: Date?
    var beamFadeOutInitialAlpha: Double = 0
    var doneStartDate: Date?

    var isAnimating: Bool {
        beamMotionOriginDate != nil || doneStartDate != nil
    }

    mutating func beginBeam(at now: Date) {
        let currentAlpha = beamAlpha(at: now)
        if beamMotionOriginDate == nil {
            beamMotionOriginDate = now
        }
        beamFadeOutStartDate = nil
        beamFadeInInitialAlpha = currentAlpha
        beamFadeInStartDate = now
        doneStartDate = nil
    }

    mutating func endBeam(at now: Date) {
        guard beamFadeOutStartDate == nil else { return }
        let currentAlpha = beamAlpha(at: now)
        if currentAlpha <= 0.001 {
            beamMotionOriginDate = nil
            beamFadeInStartDate = nil
            beamFadeOutStartDate = nil
        } else {
            beamFadeInStartDate = nil
            beamFadeOutInitialAlpha = currentAlpha
            beamFadeOutStartDate = now
        }
    }

    mutating func triggerDone(at now: Date) {
        doneStartDate = now
    }

    mutating func reset() {
        beamMotionOriginDate = nil
        beamFadeInStartDate = nil
        beamFadeInInitialAlpha = 0
        beamFadeOutStartDate = nil
        beamFadeOutInitialAlpha = 0
        doneStartDate = nil
    }

    func beamAlpha(at now: Date) -> Double {
        if let fadeOut = beamFadeOutStartDate {
            let elapsed = max(0, now.timeIntervalSince(fadeOut))
            let u = min(1, elapsed / SmartSearchGlimmerMath.beamFadeOutDuration)
            let decay = 1.0 - SmartSearchGlimmerMath.cubicBezier(u, 0.22, 1.0, 0.36, 1.0)
            return beamFadeOutInitialAlpha * decay
        }
        if let fadeIn = beamFadeInStartDate {
            let elapsed = max(0, now.timeIntervalSince(fadeIn))
            let u = min(1, elapsed / SmartSearchGlimmerMath.beamFadeInDuration)
            let ramp = SmartSearchGlimmerMath.cubicBezier(u, 0.22, 1.0, 0.36, 1.0)
            return beamFadeInInitialAlpha + (1.0 - beamFadeInInitialAlpha) * ramp
        }
        return 0
    }

    func nextCleanupDelay(at now: Date, isSearching: Bool, reduceMotion: Bool) -> TimeInterval? {
        guard !isSearching else { return nil }
        var waitSeconds: TimeInterval = 0
        var hasPending = false
        if let fadeOut = beamFadeOutStartDate {
            hasPending = true
            let remaining = SmartSearchGlimmerMath.beamFadeOutDuration - now.timeIntervalSince(fadeOut)
            waitSeconds = max(waitSeconds, max(0, remaining) + 0.04)
        }
        if let doneStart = doneStartDate {
            hasPending = true
            let duration = reduceMotion
                ? SmartSearchGlimmerMath.doneDurationReduced
                : SmartSearchGlimmerMath.doneDuration
            let remaining = duration - now.timeIntervalSince(doneStart)
            waitSeconds = max(waitSeconds, max(0, remaining) + 0.04)
        }
        return hasPending ? waitSeconds : nil
    }

    mutating func pruneExpired(at now: Date, isSearching: Bool, reduceMotion: Bool) {
        if let fadeOut = beamFadeOutStartDate,
           now.timeIntervalSince(fadeOut) >= SmartSearchGlimmerMath.beamFadeOutDuration {
            beamFadeOutStartDate = nil
            if !isSearching {
                beamFadeInStartDate = nil
                beamMotionOriginDate = nil
            }
        }
        if let doneStart = doneStartDate {
            let duration = reduceMotion
                ? SmartSearchGlimmerMath.doneDurationReduced
                : SmartSearchGlimmerMath.doneDuration
            if now.timeIntervalSince(doneStart) >= duration {
                doneStartDate = nil
            }
        }
    }
}

/// Attaches Desktop-parity `.dk-search-beam` and `.dk-search-done-ring` shimmer effects strictly
/// inside the native `UISearchTextField` / Liquid Glass search bar pill (`inset: 0; overflow: hidden`).
private struct SmartSearchBarShimmerAttachment: View {
    let isActive: Bool
    let isSearching: Bool
    let isSemantic: Bool
    let doneRingNonce: Int
    let queryText: String
    let isSearchPresented: Bool

    @Environment(\.polarAccent) private var accent
    @Environment(\.polarAccentHex) private var accentHex
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.motionReduced) private var motionReduced

    var body: some View {
        SmartSearchBarShimmerBridge(
            isActive: isActive,
            isSearching: isSearching,
            isSemantic: isSemantic,
            doneRingNonce: doneRingNonce,
            queryText: queryText,
            isSearchPresented: isSearchPresented,
            accent: accent,
            accentHex: accentHex,
            colorScheme: colorScheme,
            reduceMotion: motionReduced
        )
        .frame(width: 0, height: 0)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Shared observable state bridging `SearchView` glimmer lifecycle into the UIKit-hosted search pill overlay.
@MainActor
@Observable
private final class SmartSearchFieldShimmerState {
    var envelope = SmartSearchGlimmerEnvelope()
    var renderAsSemantic = false
    var accent: Color = PolarColors.accent
    var accentHex: String = PolarColors.defaultAccentHex
    var colorScheme: ColorScheme = .dark
    var reduceMotion = false
    var cornerRadius: CGFloat = 18

    @ObservationIgnored private var isActive = false
    @ObservationIgnored private var isSearching = false
    @ObservationIgnored private var lastSeenDoneNonce: Int
    @ObservationIgnored private var cleanupTask: Task<Void, Never>?

    init(initialDoneNonce: Int) {
        self.lastSeenDoneNonce = initialDoneNonce
    }

    func apply(
        isActive: Bool,
        isSearching: Bool,
        isSemantic: Bool,
        doneRingNonce: Int,
        accent: Color,
        accentHex: String,
        colorScheme: ColorScheme,
        reduceMotion: Bool
    ) {
        if self.accentHex != accentHex {
            self.accentHex = accentHex
            self.accent = accent
        } else if self.accent != accent {
            self.accent = accent
        }
        if self.colorScheme != colorScheme {
            self.colorScheme = colorScheme
        }
        if self.reduceMotion != reduceMotion {
            self.reduceMotion = reduceMotion
        }

        let wasActive = self.isActive
        let wasSearching = self.isSearching
        self.isActive = isActive
        self.isSearching = isSearching

        let now = Date()
        if isSearching {
            cleanupTask?.cancel()
            cleanupTask = nil
            if !wasSearching || envelope.beamMotionOriginDate == nil || envelope.beamFadeOutStartDate != nil {
                envelope.beginBeam(at: now)
            }
            if renderAsSemantic != isSemantic {
                renderAsSemantic = isSemantic
            }
        } else if wasSearching {
            envelope.endBeam(at: now)
            scheduleCleanupIfNeeded()
        }

        if wasActive && !isActive {
            envelope.doneStartDate = nil
            envelope.endBeam(at: now)
            scheduleCleanupIfNeeded()
        }

        if doneRingNonce > lastSeenDoneNonce {
            lastSeenDoneNonce = doneRingNonce
            if isActive {
                envelope.triggerDone(at: now)
                scheduleCleanupIfNeeded()
            }
        }
    }

    func reset() {
        cleanupTask?.cancel()
        cleanupTask = nil
        isActive = false
        isSearching = false
        envelope.reset()
    }

    private func scheduleCleanupIfNeeded() {
        cleanupTask?.cancel()
        cleanupTask = nil
        guard let waitSeconds = envelope.nextCleanupDelay(
            at: Date(),
            isSearching: isSearching,
            reduceMotion: reduceMotion
        ) else {
            return
        }
        cleanupTask = Task { @MainActor [weak self] in
            if waitSeconds > 0 {
                try? await Task.sleep(for: .milliseconds(Int((waitSeconds * 1000).rounded())))
            }
            guard !Task.isCancelled, let self else { return }
            self.envelope.pruneExpired(at: Date(), isSearching: self.isSearching, reduceMotion: self.reduceMotion)
            if self.envelope.nextCleanupDelay(
                at: Date(),
                isSearching: self.isSearching,
                reduceMotion: self.reduceMotion
            ) != nil {
                self.scheduleCleanupIfNeeded()
            } else {
                self.cleanupTask = nil
            }
        }
    }
}

/// Non-interactive clipped overlay container inserted directly inside the native search bar pill.
/// Tracks UIKit bounds/rotation changes and keeps corner clipping matched to the pill geometry.
@MainActor
private final class SmartSearchPillOverlayContainerView: UIView {
    private let state: SmartSearchFieldShimmerState
    private let hostingController: UIHostingController<SmartSearchFieldShimmerView>

    init(state: SmartSearchFieldShimmerState) {
        self.state = state
        self.hostingController = UIHostingController(rootView: SmartSearchFieldShimmerView(state: state))
        super.init(frame: .zero)

        isUserInteractionEnabled = false
        backgroundColor = .clear
        isOpaque = false
        clipsToBounds = true
        layer.cornerCurve = .continuous
        autoresizingMask = [.flexibleWidth, .flexibleHeight]

        if #available(iOS 16.4, *) {
            hostingController.safeAreaRegions = []
        }
        hostingController.view.backgroundColor = .clear
        hostingController.view.isOpaque = false
        hostingController.view.isUserInteractionEnabled = false
        hostingController.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        addSubview(hostingController.view)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        hostingController.view.frame = bounds
        syncCornerRadius()
    }

    func syncCornerRadius() {
        let height = bounds.height
        guard height > 1 else { return }
        let radius = Self.detectCornerRadius(for: superview, fallbackHeight: height)
        if abs(layer.cornerRadius - radius) > 0.25 {
            layer.cornerRadius = radius
        }
        if abs(state.cornerRadius - radius) > 0.25 {
            state.cornerRadius = radius
        }
    }

    private static func detectCornerRadius(for host: UIView?, fallbackHeight height: CGFloat) -> CGFloat {
        let maxRadius = height * 0.5
        if let host {
            if host.layer.cornerRadius > 1 {
                return min(host.layer.cornerRadius, maxRadius)
            }
            for subview in host.subviews where subview is UIVisualEffectView || subview is UIImageView || abs(subview.bounds.height - height) <= 4 {
                if subview.layer.cornerRadius > 1 {
                    return min(subview.layer.cornerRadius, maxRadius)
                }
                for nested in subview.subviews where abs(nested.bounds.height - height) <= 4 {
                    if nested.layer.cornerRadius > 1 {
                        return min(nested.layer.cornerRadius, maxRadius)
                    }
                }
            }
        }
        if #available(iOS 26.0, *) {
            return maxRadius
        }
        return min(10, maxRadius)
    }
}

/// Locates the live native `UISearchTextField` pill (across iOS 17–18 `navigationBarDrawer` and
/// iOS 26+ Liquid Glass `Tab(role: .search)`) and pins `SmartSearchPillOverlayContainerView` inside it.
private struct SmartSearchBarShimmerBridge: UIViewRepresentable {
    let isActive: Bool
    let isSearching: Bool
    let isSemantic: Bool
    let doneRingNonce: Int
    let queryText: String
    let isSearchPresented: Bool
    let accent: Color
    let accentHex: String
    let colorScheme: ColorScheme
    let reduceMotion: Bool

    func makeCoordinator() -> Coordinator {
        Coordinator(initialDoneNonce: doneRingNonce)
    }

    func makeUIView(context: Context) -> AnchorView {
        let view = AnchorView()
        view.isUserInteractionEnabled = false
        view.backgroundColor = .clear
        view.onWindowChange = { [weak coordinator = context.coordinator, weak view] in
            guard let coordinator, let view else { return }
            coordinator.handleWindowChange(anchorView: view)
        }
        context.coordinator.installObservers(anchorView: view)
        return view
    }

    func updateUIView(_ uiView: AnchorView, context: Context) {
        context.coordinator.update(
            anchorView: uiView,
            isActive: isActive,
            isSearching: isSearching,
            isSemantic: isSemantic,
            doneRingNonce: doneRingNonce,
            queryText: queryText,
            accent: accent,
            accentHex: accentHex,
            colorScheme: colorScheme,
            reduceMotion: reduceMotion
        )
    }

    static func dismantleUIView(_ uiView: AnchorView, coordinator: Coordinator) {
        coordinator.teardown()
    }

    final class AnchorView: UIView {
        var onWindowChange: (() -> Void)?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            onWindowChange?()
        }
    }

    @MainActor
    final class Coordinator {
        let state: SmartSearchFieldShimmerState
        private let overlayView: SmartSearchPillOverlayContainerView
        private weak var attachedHost: UIView?
        private weak var lastAnchorView: UIView?
        private var lastQueryText: String = ""
        private var observers: [NSObjectProtocol] = []
        private var retryTask: Task<Void, Never>?

        init(initialDoneNonce: Int) {
            let state = SmartSearchFieldShimmerState(initialDoneNonce: initialDoneNonce)
            self.state = state
            self.overlayView = SmartSearchPillOverlayContainerView(state: state)
        }

        func installObservers(anchorView: UIView) {
            lastAnchorView = anchorView
            guard observers.isEmpty else { return }
            let center = NotificationCenter.default
            let names: [NSNotification.Name] = [
                UITextField.textDidBeginEditingNotification,
                UITextField.textDidChangeNotification,
                UIResponder.keyboardDidShowNotification,
            ]
            for name in names {
                let token = center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated {
                        guard let self, let anchor = self.lastAnchorView, anchor.window != nil else { return }
                        self.attachIfPossible(from: anchor, allowRetry: false)
                    }
                }
                observers.append(token)
            }
        }

        func handleWindowChange(anchorView: UIView) {
            lastAnchorView = anchorView
            if anchorView.window == nil {
                retryTask?.cancel()
                retryTask = nil
                detachOverlay()
            } else {
                attachIfPossible(from: anchorView, allowRetry: state.envelope.isAnimating)
            }
        }

        func update(
            anchorView: UIView,
            isActive: Bool,
            isSearching: Bool,
            isSemantic: Bool,
            doneRingNonce: Int,
            queryText: String,
            accent: Color,
            accentHex: String,
            colorScheme: ColorScheme,
            reduceMotion: Bool
        ) {
            lastAnchorView = anchorView
            lastQueryText = queryText
            state.apply(
                isActive: isActive,
                isSearching: isSearching,
                isSemantic: isSemantic,
                doneRingNonce: doneRingNonce,
                accent: accent,
                accentHex: accentHex,
                colorScheme: colorScheme,
                reduceMotion: reduceMotion
            )

            guard anchorView.window != nil else {
                detachOverlay()
                return
            }

            if state.envelope.isAnimating || attachedHost != nil {
                attachIfPossible(from: anchorView, allowRetry: state.envelope.isAnimating)
            }
        }

        func teardown() {
            retryTask?.cancel()
            retryTask = nil
            for token in observers {
                NotificationCenter.default.removeObserver(token)
            }
            observers.removeAll()
            detachOverlay()
            state.reset()
        }

        private func detachOverlay() {
            overlayView.removeFromSuperview()
            attachedHost = nil
        }

        private func attachIfPossible(from anchorView: UIView, allowRetry: Bool) {
            guard let host = Self.resolveSearchPillHost(from: anchorView, queryText: lastQueryText) else {
                if allowRetry {
                    scheduleRetry(from: anchorView)
                }
                return
            }

            retryTask?.cancel()
            retryTask = nil

            if attachedHost !== host || overlayView.superview !== host {
                overlayView.removeFromSuperview()
                overlayView.frame = host.bounds
                host.addSubview(overlayView)
                attachedHost = host
            } else if overlayView.frame != host.bounds {
                overlayView.frame = host.bounds
            }
            host.bringSubviewToFront(overlayView)
            overlayView.syncCornerRadius()
        }

        private func scheduleRetry(from anchorView: UIView) {
            retryTask?.cancel()
            retryTask = Task { @MainActor [weak self, weak anchorView] in
                for _ in 0..<5 {
                    try? await Task.sleep(for: .milliseconds(70))
                    guard !Task.isCancelled, let self, let anchorView, anchorView.window != nil else { return }
                    if let host = Self.resolveSearchPillHost(from: anchorView, queryText: self.lastQueryText) {
                        if self.attachedHost !== host || self.overlayView.superview !== host {
                            self.overlayView.removeFromSuperview()
                            self.overlayView.frame = host.bounds
                            host.addSubview(self.overlayView)
                            self.attachedHost = host
                        }
                        host.bringSubviewToFront(self.overlayView)
                        self.overlayView.syncCornerRadius()
                        return
                    }
                }
            }
        }

        private static func resolveSearchPillHost(from anchorView: UIView, queryText: String) -> UIView? {
            guard let window = anchorView.window else { return nil }

            // 1. Classic iOS 17–18 / iPad top searchController on our owning view controller chain.
            var responder: UIResponder? = anchorView.next
            while let current = responder {
                if let vc = current as? UIViewController {
                    if let tf = vc.navigationItem.searchController?.searchBar.searchTextField,
                       isUsableSearchField(tf, in: window) {
                        return resolvePillContainer(for: tf)
                    }
                }
                responder = current.next
            }

            // 2. iOS 26+ Liquid Glass `Tab(role: .search)` hosts `UISearchTextField` inside the
            //    tab bar / floating search accessory hierarchy rather than `navigationItem`.
            var candidates: [UISearchTextField] = []
            collectSearchTextFields(in: window, window: window, out: &candidates)
            guard !candidates.isEmpty else { return nil }

            let trimmed = queryText.trimmingCharacters(in: .whitespacesAndNewlines)
            let best = candidates.max { lhs, rhs in
                score(lhs, trimmedQuery: trimmed) < score(rhs, trimmedQuery: trimmed)
            }
            guard let field = best else { return nil }
            return resolvePillContainer(for: field)
        }

        private static func score(_ field: UISearchTextField, trimmedQuery: String) -> Int {
            var value = Int(field.bounds.width.rounded())
            if field.isFirstResponder { value += 10_000 }
            if !trimmedQuery.isEmpty {
                let fieldText = field.text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                if fieldText == trimmedQuery {
                    value += 5_000
                }
            }
            if hasAncestor(ofType: UISearchBar.self, from: field) {
                value += 500
            }
            return value
        }

        private static func isUsableSearchField(_ field: UISearchTextField, in window: UIWindow) -> Bool {
            guard field.window === window,
                  !field.isHidden,
                  field.alpha > 0.01,
                  field.bounds.width >= 80,
                  field.bounds.height >= 24 else {
                return false
            }
            var parent = field.superview
            while let current = parent {
                if current.isHidden || current.alpha <= 0.01 { return false }
                parent = current.superview
            }
            let frameInWindow = field.convert(field.bounds, to: window)
            return window.bounds.intersects(frameInWindow)
        }

        private static func collectSearchTextFields(
            in view: UIView,
            window: UIWindow,
            out: inout [UISearchTextField]
        ) {
            if view.isHidden || view.alpha <= 0.01 { return }
            if let tf = view as? UISearchTextField {
                if isUsableSearchField(tf, in: window) {
                    out.append(tf)
                }
                return
            }
            for subview in view.subviews {
                collectSearchTextFields(in: subview, window: window, out: &out)
            }
        }

        private static func hasAncestor<T: UIView>(ofType _: T.Type, from view: UIView) -> Bool {
            var parent = view.superview
            while let current = parent {
                if current is T { return true }
                parent = current.superview
            }
            return false
        }

        /// On iOS 26+ Liquid Glass, `UISearchTextField` may be inset inside a capsule glass platter;
        /// promote to that tight pill wrapper when it clearly wraps only the field, otherwise attach
        /// directly to `UISearchTextField`.
        private static func resolvePillContainer(for field: UISearchTextField) -> UIView {
            guard #available(iOS 26.0, *) else { return field }

            var candidate = field.superview
            for _ in 0..<2 {
                guard let view = candidate else { break }
                if view is UISearchBar || view is UITabBar || view is UINavigationBar || view is UIWindow {
                    break
                }
                let h = view.bounds.height
                let w = view.bounds.width
                let isPillSized = h >= max(34, field.bounds.height)
                    && h <= 58
                    && w >= field.bounds.width
                    && w <= field.bounds.width + 44
                let isEnclosingPill = h > field.bounds.height + 2 || w > field.bounds.width + 6
                if isPillSized && isEnclosingPill && hasRoundedPillAppearance(view) {
                    return view
                }
                candidate = view.superview
            }
            return field
        }

        private static func hasRoundedPillAppearance(_ view: UIView) -> Bool {
            let threshold = view.bounds.height * 0.35
            if view.layer.cornerRadius >= threshold || view is UIVisualEffectView {
                return true
            }
            for subview in view.subviews {
                let matchesBounds = abs(subview.bounds.width - view.bounds.width) <= 4
                    && abs(subview.bounds.height - view.bounds.height) <= 4
                if matchesBounds && (subview is UIVisualEffectView || subview.layer.cornerRadius >= threshold) {
                    return true
                }
            }
            return false
        }
    }
}

/// Desktop-parity `.dk-search-beam` + `.dk-search-done-ring` rendered strictly INSIDE the search bar pill:
/// - Active beam: inward-rising radial spectrum bloom (`bottom: -10px`, `blur(10.5)`) + `2pt` inner bottom
///   spectrum hairline gliding symmetrically left↔right (`1.25s`, edge-masked `2%..12%..88%..98%`).
/// - Completion ring: one-shot `1.75pt` conic-gradient ring (`180° -> 585°`, `960ms`) tracing cleanly
///   around the inner edge of the search bar pill.
/// - Mounts `TimelineView(.animation)` strictly while animating (`0%` idle CPU/battery).
private struct SmartSearchFieldShimmerView: View {
    let state: SmartSearchFieldShimmerState

    var body: some View {
        Group {
            if state.envelope.isAnimating {
                TimelineView(.animation) { timeline in
                    shimmerContent(at: timeline.date)
                }
            } else {
                Color.clear
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private func shimmerContent(at now: Date) -> some View {
        let spectrum = SmartSearchSpectrum.resolve(accent: state.accent, accentHex: state.accentHex)
        let isDark = state.colorScheme != .light
        let reduced = state.reduceMotion
        let activeAlpha = state.envelope.beamAlpha(at: now)
        let motionOrigin = state.envelope.beamMotionOriginDate
        let doneOrigin = state.envelope.doneStartDate
        let shape = RoundedRectangle(cornerRadius: state.cornerRadius, style: .continuous)

        let hairlineGradient = Gradient(stops: [
            .init(color: .clear, location: 0.0),
            .init(color: spectrum.cool.opacity(0.50), location: 0.16),
            .init(color: spectrum.cool, location: 0.34),
            .init(color: spectrum.mid, location: 0.52),
            .init(color: spectrum.warm, location: 0.70),
            .init(color: spectrum.warm.opacity(0.50), location: 0.86),
            .init(color: .clear, location: 1.0),
        ])
        let bloomGradient = Gradient(stops: [
            .init(color: spectrum.warm, location: 0.0),
            .init(color: spectrum.mid, location: 0.38),
            .init(color: spectrum.cool, location: 0.72),
            .init(color: .clear, location: 1.0),
        ])

        ZStack {
            // 1. Active searching beam (`.dk-search-beam`), rising upward from the pill's inner bottom edge
            if activeAlpha > 0.001, let origin = motionOrigin {
                Canvas(opaque: false, rendersAsynchronously: false) { context, size in
                    let width = size.width
                    let height = size.height
                    guard width > 1, height > 1 else { return }

                    let elapsed = max(0, now.timeIntervalSince(origin))
                    let beamWidth = width * 0.68
                    let pulse = reduced ? SmartSearchGlimmerMath.reducedPulse(elapsed: elapsed) : 1.0
                    let effectiveAlpha = activeAlpha * pulse

                    let beamX: CGFloat = if reduced {
                        (width - beamWidth) * 0.5
                    } else {
                        // Matches CSS `left: -30%` + `translateX(0% -> 135%)` of `width: 68%` (`0.918 * width`).
                        (-0.30 * width) + CGFloat(SmartSearchGlimmerMath.beamGlide(elapsed: elapsed)) * (0.92 * width)
                    }
                    let beamCenterX = beamX + beamWidth * 0.5

                    let bloomBase: Double = isDark
                        ? (state.renderAsSemantic ? 0.78 : 0.44)
                        : (state.renderAsSemantic ? 0.42 : 0.24)
                    let hairlineBase: Double = isDark
                        ? (state.renderAsSemantic ? 0.96 : 0.60)
                        : (state.renderAsSemantic ? 0.80 : 0.50)

                    // Soft radial spectrum bloom rising upward inside the search pill (`bottom: -10px; height: 28px`)
                    context.drawLayer { layer in
                        layer.opacity = bloomBase * effectiveAlpha
                        layer.addFilter(.blur(radius: 10.5))
                        let bloomHeight = max(24, min(32, height * 0.64))
                        let bloomRect = CGRect(
                            x: beamX,
                            y: height - bloomHeight + 10,
                            width: beamWidth,
                            height: bloomHeight
                        )
                        layer.fill(
                            Path(ellipseIn: bloomRect),
                            with: .radialGradient(
                                bloomGradient,
                                center: CGPoint(x: beamCenterX, y: height - 1),
                                startRadius: 0,
                                endRadius: max(1, beamWidth * 0.48)
                            )
                        )
                    }

                    // Crisp 2pt spectrum hairline hugging the pill's inner bottom edge (`bottom: 0; height: 2px`)
                    context.drawLayer { layer in
                        layer.opacity = hairlineBase * effectiveAlpha
                        let hairlineRect = CGRect(x: beamX, y: height - 2.0, width: beamWidth, height: 2.0)
                        layer.fill(
                            Path(roundedRect: hairlineRect, cornerRadius: 1.0),
                            with: .linearGradient(
                                hairlineGradient,
                                startPoint: CGPoint(x: beamX, y: height - 1.0),
                                endPoint: CGPoint(x: beamX + beamWidth, y: height - 1.0)
                            )
                        )
                    }
                }
                .mask {
                    // Horizontal edge mask matching `desk.css:2902` (`2% -> 12%..88% -> 98%`)
                    LinearGradient(
                        stops: [
                            .init(color: .clear, location: 0.02),
                            .init(color: .black, location: 0.12),
                            .init(color: .black, location: 0.88),
                            .init(color: .clear, location: 0.98),
                        ],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                }
            }

            // 2. One-shot conic completion ring (`.dk-search-done-ring`, `960ms`, `180° -> 585°`)
            if let doneOrigin {
                let duration = reduced
                    ? SmartSearchGlimmerMath.doneDurationReduced
                    : SmartSearchGlimmerMath.doneDuration
                let progress = now.timeIntervalSince(doneOrigin) / duration
                let doneAlpha = SmartSearchGlimmerMath.doneOpacityEnvelope(progress: progress)
                if doneAlpha > 0.001 {
                    if reduced {
                        shape
                            .strokeBorder(
                                LinearGradient(
                                    colors: [spectrum.cool, spectrum.mid, spectrum.warm],
                                    startPoint: .leading,
                                    endPoint: .trailing
                                ),
                                lineWidth: 1.5
                            )
                            .opacity((isDark ? 0.72 : 0.56) * doneAlpha)
                    } else {
                        let eased = SmartSearchGlimmerMath.cubicBezier(progress, 0.22, 0.88, 0.30, 1.0)
                        let ringGradient = AngularGradient(
                            gradient: Gradient(stops: [
                                .init(color: .clear, location: 0.0),
                                .init(color: .clear, location: 0.361),
                                .init(color: spectrum.cool.opacity(0.35), location: 0.500),
                                .init(color: spectrum.cool, location: 0.625),
                                .init(color: spectrum.mid, location: 0.764),
                                .init(color: spectrum.warm, location: 0.875),
                                .init(color: spectrum.warm.opacity(0.45), location: 0.944),
                                .init(color: .clear, location: 1.0),
                            ]),
                            center: .center,
                            angle: .degrees(90.0 + eased * 405.0)
                        )

                        shape
                            .strokeBorder(ringGradient, lineWidth: 3.5)
                            .blur(radius: 4)
                            .clipShape(shape)
                            .opacity((isDark ? 0.24 : 0.14) * doneAlpha)

                        shape
                            .strokeBorder(ringGradient, lineWidth: 1.75)
                            .opacity((isDark ? 0.94 : 0.74) * doneAlpha)
                    }
                }
            }
        }
        .clipShape(shape)
    }
}

/// Circular portrait avatar that top-aligns face crops so vertical headshots never slice foreheads,
/// falling back gracefully to monogram initials when artwork is unavailable.
private struct TopAlignedPortraitAvatar: View {
    let url: String?
    let name: String
    let size: CGFloat
    var borderWidth: CGFloat = 0.75
    var maxPixelSize: Int = 240

    @Environment(\.motionReduced) private var reduceMotion
    @State private var image: UIImage?
    @State private var loadedURL: String?
    @State private var failed = false

    private var cleanedURL: String? {
        guard let trimmed = url?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        return trimmed
    }

    init(url: String?, name: String, size: CGFloat, borderWidth: CGFloat = 0.75, maxPixelSize: Int = 240) {
        self.url = url
        self.name = name
        self.size = size
        self.borderWidth = borderWidth
        self.maxPixelSize = maxPixelSize

        if let trimmed = url?.trimmingCharacters(in: .whitespacesAndNewlines),
           !trimmed.isEmpty,
           !ImagePipeline.shared.isKnownMissing(trimmed),
           let cached = ImagePipeline.shared.cachedImageNow(for: trimmed, sizes: [maxPixelSize, 320, 420, 520, 640]) {
            _image = State(initialValue: cached)
            _loadedURL = State(initialValue: trimmed)
        }
    }

    var body: some View {
        let currentURL = cleanedURL
        let displayed = (loadedURL != nil && loadedURL == currentURL) ? image : nil

        PolarColors.surfaceElevated
            .frame(width: size, height: size)
            .overlay(alignment: .top) {
                if let displayed {
                    Image(uiImage: displayed)
                        .resizable()
                        .aspectRatio(contentMode: .fill)
                        .transition(reduceMotion ? .identity : .opacity)
                }
            }
            .overlay {
                if displayed == nil {
                    if currentURL == nil || failed {
                        Text(Self.initials(of: name))
                            .font(.polar(size * 0.30, weight: .bold, relativeTo: .headline))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                    } else {
                        PolarSkeleton(cornerRadius: size / 2)
                    }
                }
            }
            .clipShape(Circle())
            .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: borderWidth))
            .accessibilityHidden(true)
            .task(id: currentURL ?? "") {
                failed = false
                guard let target = currentURL else {
                    image = nil
                    loadedURL = nil
                    failed = true
                    return
                }
                if loadedURL == target, image != nil { return }
                if ImagePipeline.shared.isKnownMissing(target) {
                    image = nil
                    loadedURL = nil
                    failed = true
                    return
                }
                if let cached = ImagePipeline.shared.cachedImageNow(for: target, sizes: [maxPixelSize, 320, 420, 520, 640]) {
                    image = cached
                    loadedURL = target
                    return
                }
                image = nil
                loadedURL = nil
                if let loaded = await ImagePipeline.shared.load(urlString: target, maxPixelSize: maxPixelSize) {
                    guard !Task.isCancelled else { return }
                    if reduceMotion {
                        image = loaded
                        loadedURL = target
                    } else {
                        withAnimation(PolarMotion.imageFade) {
                            image = loaded
                            loadedURL = target
                        }
                    }
                } else if !Task.isCancelled {
                    failed = true
                }
            }
    }

    private static func initials(of name: String) -> String {
        let parts = name.split(whereSeparator: \.isWhitespace)
        let first = parts.first?.first.map(String.init) ?? ""
        let last = parts.count > 1 ? (parts.last?.first.map(String.init) ?? "") : ""
        let joined = (first + last).uppercased()
        return joined.isEmpty ? "?" : joined
    }
}

private struct SelectedPersonItem: Identifiable {
    let person: PersonResult
    var id: UInt64 { person.id }
}

// MARK: - Person Detail Sheet (`src/screens/Person.tsx` parity via `PolarClient.person(tmdbId:)`)

private struct PersonDetailSheet: View {
    enum CreditDepartment: String, CaseIterable, Identifiable {
        case acting = "Acting"
        case directing = "Directing"
        case writing = "Writing"
        var id: String { rawValue }
        var roleListKey: String { rawValue.lowercased() }
        var label: String {
            switch self {
            case .acting: PolarL10n.string("apple_browse.deptActing", defaultValue: "Acting")
            case .directing: PolarL10n.string("apple_browse.deptDirecting", defaultValue: "Directing")
            case .writing: PolarL10n.string("apple_browse.deptWriting", defaultValue: "Writing")
            }
        }
    }

    enum KindFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case movie = "Movies"
        case series = "Shows"
        var id: String { rawValue }
        var label: String {
            switch self {
            case .all: PolarL10n.string("apple_browse.scopeAll", defaultValue: "All")
            case .movie: L10n.Nav.movies
            case .series: PolarL10n.string("apple_browse.shows", defaultValue: "Shows")
            }
        }
    }

    let person: PersonResult
    @Bindable var model: AppModel
    let onSelectCard: (Card) -> Void
    var onQuickPlayCard: ((Card) -> Void)? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarL10n) private var polarL10n
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    @State private var details: PersonPageInfo?
    @State private var loading = true
    @State private var errorMessage: String?
    @State private var expandedBio = false
    @State private var department: CreditDepartment = .acting
    @State private var kindFilter: KindFilter = .all

    private var isRegularWidth: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var usesTwoColumnCredits: Bool {
        isRegularWidth || verticalSizeClass == .compact
    }

    private var horizontalGutter: CGFloat {
        isRegularWidth ? 26 : PolarSpacing.md
    }

    private var shelfPosterWidth: CGFloat {
        isRegularWidth ? max(164, cardStyle.posterWidth) : cardStyle.posterWidth
    }

    private var availableDepartments: [(dept: CreditDepartment, cards: [Card])] {
        guard let details else { return [] }
        var out: [(CreditDepartment, [Card])] = []
        if !details.acting.isEmpty { out.append((.acting, Self.deduplicated(details.acting))) }
        if !details.directing.isEmpty { out.append((.directing, Self.deduplicated(details.directing))) }
        if !details.writing.isEmpty { out.append((.writing, Self.deduplicated(details.writing))) }
        return out
    }

    private var activeDepartmentEntry: (dept: CreditDepartment, cards: [Card])? {
        availableDepartments.first(where: { $0.dept == department }) ?? availableDepartments.first
    }

    private var knownForCards: [Card] {
        guard let firstDept = availableDepartments.first?.cards, firstDept.count > 6 else { return [] }
        let count = firstDept.count >= 12 ? 8 : min(6, firstDept.count - 1)
        return Array(firstDept.prefix(count))
    }

    private var activeCards: [Card] {
        let base = activeDepartmentEntry?.cards ?? []
        let filtered: [Card] = switch kindFilter {
        case .all: base
        case .movie: base.filter { $0.kind == "movie" }
        case .series: base.filter { $0.kind == "series" }
        }
        // Deduplicate Known For items from the top of Credits in the primary department's unfiltered list.
        if kindFilter == .all,
           !knownForCards.isEmpty,
           activeDepartmentEntry?.dept == availableDepartments.first?.dept {
            let knownIds = Set(knownForCards.map(\.id))
            let remaining = filtered.filter { !knownIds.contains($0.id) }
            if !remaining.isEmpty {
                return remaining
            }
        }
        return filtered
    }

    private var hasBothKindsInActiveDepartment: Bool {
        let base = activeDepartmentEntry?.cards ?? []
        return base.contains(where: { $0.kind == "movie" }) && base.contains(where: { $0.kind == "series" })
    }

    private var roleMap: [String: PersonRoleInfo] {
        guard let details else { return [:] }
        let key = (activeDepartmentEntry?.dept ?? .acting).roleListKey
        var out: [String: PersonRoleInfo] = [:]
        for role in details.roles where role.list.caseInsensitiveCompare(key) == .orderedSame {
            if out[role.id] == nil { out[role.id] = role }
        }
        return out
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: PolarSpacing.lg) {
                    headerSection

                    Group {
                        if loading {
                            loadingSkeleton
                                .transition(.opacity)
                        } else if let errorMessage {
                            PolarErrorState(
                                title: PolarL10n.string("apple_browse.loadPersonFailed", defaultValue: "Couldn't Load Profile"),
                                message: errorMessage,
                                icon: "wifi.exclamationmark",
                                isRetrying: loading,
                                onRetry: {
                                    Task { await loadPerson() }
                                }
                            )
                            .padding(.top, 16)
                            .transition(.opacity)
                        } else if let details {
                            Group {
                                if let bio = details.biography, !bio.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                    bioSection(bio)
                                }

                                factsCard(details)

                                if !knownForCards.isEmpty {
                                    knownForSection
                                }

                                if !availableDepartments.isEmpty {
                                    creditsSection
                                } else {
                                    PolarEmptyState(
                                        icon: "film.stack",
                                        title: PolarL10n.string("apple_browse.noCreditsFound", defaultValue: "No Credits Found"),
                                        message: PolarL10n.format(
                                            "apple_browse.noCreditsForPerson",
                                            defaultValue: "No titles to show for %1$@.",
                                            details.name
                                        ),
                                        compact: true
                                    )
                                    .padding(.top, 12)
                                }
                            }
                            .transition(.opacity)
                        }
                    }
                    .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: loading)
                }
                .padding(.vertical, PolarSpacing.md)
            }
            .polarImmediateScrollTouches()
            .background(PolarColors.sheet.ignoresSafeArea())
            .navigationTitle(details?.name ?? person.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(L10n.Common.done) { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
            .task {
                await loadPerson()
            }
        }
    }

    private var headerSection: some View {
        HStack(spacing: 16) {
            TopAlignedPortraitAvatar(
                url: details?.photo ?? person.photo,
                name: details?.name ?? person.name,
                size: 88,
                borderWidth: 1,
                maxPixelSize: 320
            )

            VStack(alignment: .leading, spacing: 4) {
                Text(details?.name ?? person.name)
                    .polarText(.pageTitle)
                    .foregroundStyle(PolarColors.ink)
                if let known = details?.knownFor ?? person.knownFor, !known.isEmpty {
                    Text(known)
                        .polarText(.meta)
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, horizontalGutter)
    }

    private func bioSection(_ bio: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            PolarSectionHeader(PolarL10n.string("apple_browse.biography", defaultValue: "Biography"))
            Text(bio)
                .polarText(.body)
                .foregroundStyle(PolarColors.inkSecondary)
                .lineLimit(expandedBio ? nil : 4)
            if bio.count > 180 {
                Button(
                    expandedBio
                        ? L10n.Common.showLess
                        : PolarL10n.string("apple_browse.readMore", defaultValue: "Read More")
                ) {
                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                        expandedBio.toggle()
                    }
                }
                .font(.polar(13, weight: .semibold, relativeTo: .footnote))
                .foregroundStyle(PolarColors.ink)
                .frame(minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
                .buttonStyle(PolarPressStyle())
            }
        }
        .padding(.horizontal, horizontalGutter)
    }

    @ViewBuilder
    private func factsCard(_ info: PersonPageInfo) -> some View {
        let rows: [(id: String, label: String, value: String)] = [
            info.born.flatMap {
                $0.isEmpty ? nil : ("born", PolarL10n.string("apple_browse.personBorn", defaultValue: "Born"), $0)
            },
            info.died.flatMap {
                $0.isEmpty ? nil : ("died", PolarL10n.string("apple_browse.personDied", defaultValue: "Died"), $0)
            },
            info.birthplace.flatMap {
                $0.isEmpty ? nil : ("birthplace", PolarL10n.string("apple_browse.personBirthplace", defaultValue: "Birthplace"), $0)
            },
        ].compactMap { $0 }

        if !rows.isEmpty {
            VStack(alignment: .leading, spacing: dynamicTypeSize.isAccessibilitySize ? 10 : 8) {
                ForEach(rows, id: \.id) { row in
                    Group {
                        if dynamicTypeSize.isAccessibilitySize {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(row.label)
                                    .polarText(.micro)
                                    .foregroundStyle(PolarColors.inkTertiary)
                                Text(row.value)
                                    .polarText(.caption)
                                    .foregroundStyle(PolarColors.ink)
                                    .monospacedDigit()
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        } else {
                            HStack(alignment: .top) {
                                Text(row.label)
                                    .polarText(.micro)
                                    .foregroundStyle(PolarColors.inkTertiary)
                                    .frame(width: 86, alignment: .leading)
                                Text(row.value)
                                    .polarText(.caption)
                                    .foregroundStyle(PolarColors.ink)
                                    .monospacedDigit()
                                Spacer()
                            }
                        }
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            .padding(14)
            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
            )
            .padding(.horizontal, horizontalGutter)
        }
    }

    private var knownForSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(PolarL10n.string("apple_browse.knownFor", defaultValue: "Known For"))
                .padding(.horizontal, horizontalGutter)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: isRegularWidth ? 16 : PolarSpacing.xs) {
                    ForEach(knownForCards, id: \.id) { card in
                        Button {
                            onSelectCard(card)
                        } label: {
                            PosterCard(card: card, isSaved: model.isSaved(card.id))
                                .frame(width: shelfPosterWidth)
                        }
                        .buttonStyle(PosterPressStyle())
                        .contextMenu {
                            CardContextMenu(
                                card: card,
                                model: model,
                                onQuickPlay: onQuickPlayCard.map { handler in { handler(card) } }
                            )
                        }
                    }
                }
                .padding(.horizontal, horizontalGutter)
            }
            .polarImmediateScrollTouches()
            .id(polarL10n.layoutDirection)
        }
    }

    private var creditsSection: some View {
        let roles = roleMap
        let credits = activeCards
        return VStack(alignment: .leading, spacing: 10) {
            PolarSectionHeader(PolarL10n.string("apple_browse.credits", defaultValue: "Credits"), count: credits.count)
                .padding(.horizontal, horizontalGutter)

            if availableDepartments.count > 1 || hasBothKindsInActiveDepartment {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: PolarSpacing.xs) {
                        if availableDepartments.count > 1 {
                            ForEach(availableDepartments, id: \.dept) { entry in
                                PolarChip(entry.dept.label, selected: entry.dept == department) {
                                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                        department = entry.dept
                                        kindFilter = .all
                                    }
                                }
                            }
                        }

                        if hasBothKindsInActiveDepartment {
                            ForEach(KindFilter.allCases) { k in
                                PolarChip(k.label, selected: kindFilter == k) {
                                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                        kindFilter = k
                                    }
                                }
                            }
                        }
                    }
                    .padding(.horizontal, horizontalGutter)
                }
                .polarImmediateScrollTouches()
                .id(polarL10n.layoutDirection)
            }

            if usesTwoColumnCredits {
                LazyVGrid(
                    columns: [GridItem(.flexible(), spacing: 14), GridItem(.flexible(), spacing: 14)],
                    spacing: 10
                ) {
                    ForEach(credits, id: \.id) { card in
                        creditRow(card, role: roles[card.id])
                    }
                }
                .padding(.horizontal, horizontalGutter)
            } else {
                LazyVStack(spacing: 8) {
                    ForEach(credits, id: \.id) { card in
                        creditRow(card, role: roles[card.id])
                    }
                }
                .padding(.horizontal, horizontalGutter)
            }
        }
    }

    private func creditRow(_ card: Card, role: PersonRoleInfo?) -> some View {
        Button {
            onSelectCard(card)
        } label: {
            HStack(spacing: 12) {
                PolarImage(url: card.poster ?? card.background, maxPixelSize: 180)
                    .frame(width: 44, height: 66)
                    .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                            .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                    )

                VStack(alignment: .leading, spacing: 3) {
                    Text(card.name)
                        .polarText(.headline)
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(1)

                    if let roleName = role?.name, !roleName.isEmpty {
                        Text(roleDetail(name: roleName, episodes: role?.episodes))
                            .polarText(.caption)
                            .foregroundStyle(PolarColors.inkSecondary)
                            .monospacedDigit()
                            .lineLimit(1)
                    }

                    HStack(spacing: 6) {
                        Text(PolarCatalogL10n.mediaKindLabel(card.kind))
                        if let year = card.releaseInfo, !year.isEmpty {
                            Text("·")
                            Text(year).monospacedDigit()
                        }
                        if cardStyle.ratingsShown, let rating = card.rating, !rating.isEmpty {
                            Text("·")
                            PolarInlineRating(rating: rating)
                        }
                    }
                    .font(.polar(11, weight: .regular, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.inkTertiary)
                }
                Spacer()
                Image(systemName: "chevron.forward")
                    .font(.polar(12, weight: .semibold, relativeTo: .caption))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            .padding(10)
            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
            )
        }
        .buttonStyle(PosterPressStyle())
        .hoverEffect(.highlight)
        .accessibilityLabel(creditAccessibilityLabel(card, role: role))
        .contextMenu {
            CardContextMenu(
                card: card,
                model: model,
                onQuickPlay: onQuickPlayCard.map { handler in { handler(card) } }
            )
        }
    }

    private func creditAccessibilityLabel(_ card: Card, role: PersonRoleInfo?) -> String {
        var parts = [card.name]
        if let roleName = role?.name, !roleName.isEmpty {
            parts.append(roleDetail(name: roleName, episodes: role?.episodes))
        }
        parts.append(PolarCatalogL10n.mediaKindLabel(card.kind))
        if let year = card.releaseInfo, !year.isEmpty {
            parts.append(year)
        }
        if cardStyle.ratingsShown, let rating = card.rating, !rating.isEmpty {
            parts.append(PolarL10n.format("apple_browse.a11yRated", defaultValue: "Rated %1$@", rating))
        }
        if model.isSaved(card.id) {
            parts.append(L10n.Detail.inLibrary)
        }
        return parts.joined(separator: ", ")
    }

    private var loadingSkeleton: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 8) {
                PolarSkeleton(cornerRadius: 0, staggerIndex: 0).frame(height: 14)
                PolarSkeleton(cornerRadius: 0, staggerIndex: 1).frame(height: 14)
                PolarSkeleton(cornerRadius: 0, staggerIndex: 2).frame(width: 210, height: 14)
            }
            .padding(.horizontal, horizontalGutter)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: isRegularWidth ? 16 : PolarSpacing.xs) {
                    ForEach(0..<4, id: \.self) { idx in
                        VStack(alignment: .leading, spacing: 6) {
                            PolarSkeleton(cornerRadius: 0, staggerIndex: 3 + idx)
                                .frame(width: shelfPosterWidth, height: shelfPosterWidth * 1.5)
                            if cardStyle.showTitles {
                                PolarSkeleton(cornerRadius: 0, staggerIndex: 3 + idx)
                                    .frame(width: shelfPosterWidth * 0.78, height: 11)
                            }
                        }
                    }
                }
                .padding(.horizontal, horizontalGutter)
            }
            .scrollDisabled(true)
            .id(polarL10n.layoutDirection)
        }
        .accessibilityHidden(true)
    }

    private func roleDetail(name: String, episodes: UInt32?) -> String {
        if let eps = episodes, eps > 0 {
            let episodesText = PolarL10n.format(
                "apple_browse.episodeCount",
                defaultValue: "%1$lld episodes",
                Int64(eps)
            )
            return PolarL10n.format(
                "apple_browse.roleWithEpisodes",
                defaultValue: "%1$@ · %2$@",
                name,
                episodesText
            )
        }
        return name
    }

    private static func deduplicated(_ cards: [Card]) -> [Card] {
        var seen = Set<String>()
        return cards.filter { seen.insert($0.id).inserted }
    }

    private func loadPerson() async {
        guard let client = model.client else { return }
        let viewing = ViewingLimit.active(for: model)
        loading = true
        errorMessage = nil
        do {
            let fetched = try await client.person(tmdbId: person.id)
            guard !Task.isCancelled else { return }
            let resolved: PersonPageInfo
            if viewing.isRestricted {
                let acting = await ViewingLimitCertificationResolver.shared.filterCards(fetched.acting, limit: viewing, client: client)
                let directing = await ViewingLimitCertificationResolver.shared.filterCards(fetched.directing, limit: viewing, client: client)
                let writing = await ViewingLimitCertificationResolver.shared.filterCards(fetched.writing, limit: viewing, client: client)
                guard !Task.isCancelled else { return }
                resolved = PersonPageInfo(
                    id: fetched.id,
                    name: fetched.name,
                    photo: fetched.photo,
                    biography: fetched.biography,
                    born: fetched.born,
                    died: fetched.died,
                    birthplace: fetched.birthplace,
                    knownFor: fetched.knownFor,
                    acting: acting,
                    directing: directing,
                    writing: writing,
                    roles: fetched.roles
                )
            } else {
                resolved = fetched
            }
            details = resolved
            if resolved.acting.isEmpty {
                if !resolved.directing.isEmpty { department = .directing }
                else if !resolved.writing.isEmpty { department = .writing }
            }
            let prefetchURLs = Array(knownForCards.prefix(10) + activeCards.prefix(8))
                .compactMap { $0.poster ?? $0.background }
                .filter { !$0.isEmpty }
            if !prefetchURLs.isEmpty {
                await ImagePipeline.shared.prefetch(urls: prefetchURLs, maxPixelSize: 480)
            }
        } catch {
            if !Task.isCancelled {
                errorMessage = error.localizedDescription
            }
        }
        loading = false
    }
}
