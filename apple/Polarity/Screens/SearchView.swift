import PolarKit
import SwiftUI

// MARK: - Smart Search v2 Helpers (Rust-authoritative via `PolarClient.smartSearchV2`)

private enum SmartSearchHelpers {
    static let vibePrompts: [String] = [
        "comforting christmas movie",
        "cozy anime without fighting",
        "slow burn korean revenge thriller",
        "like inception but funnier",
        "a24 slow burn horror",
        "fun sci-fi movie not depressing",
    ]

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

    static func subtitle(for hit: SmartHitFfi, hydrated: Card?) -> String {
        var parts: [String] = []
        if hit.year > 0 { parts.append("\(hit.year)") }
        if hit.runtime > 0 { parts.append("\(hit.runtime)m") }
        if let rating = hydrated?.rating, !rating.isEmpty {
            parts.append("★ \(rating)")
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
}

// MARK: - Search View (Breathable Netflix Craft)

struct SearchView: View {
    enum ResultScope: String, Hashable {
        case all = "All"
        case movies = "Movies"
        case series = "Series"
        case anime = "Anime"
        case people = "People"
    }

    @Bindable var model: AppModel
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.titleDrawer) private var drawer

    @State private var query = ""
    @State private var committedQuery = ""
    @State private var results: SearchResponse?
    @State private var smartOutput: SmartSearchOutputFfi?
    @State private var hydratedById: [String: Card] = [:]
    @State private var animeResults: [AnimeCard] = []
    @State private var searchingPhaseA = false
    @State private var searchingPhaseB = false
    @State private var searchError: String?
    @State private var retryNonce = 0
    @State private var scope: ResultScope = .all
    @State private var excludedSignalIDs: [String] = []
    @State private var activePivot: SmartPivotInput?
    @State private var trendingPicks: [Card] = []
    @State private var loadingTrending = true
    @State private var selectedPerson: SelectedPersonItem?
    @State private var pendingDrawerCard: Card?
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingId: String?

    private static let quickGenres = ["Action", "Comedy", "Drama", "Sci-Fi", "Horror", "Thriller", "Romance", "Documentary"]

    private var columns: [GridItem] {
        let min = cardStyle.posterWidth - 2
        return [GridItem(.adaptive(minimum: min, maximum: min * 1.5), spacing: 10)]
    }

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var hasActiveSearch: Bool {
        activePivot != nil || trimmedQuery.count >= SmartSearchHelpers.minLength(for: trimmedQuery)
    }

    private var activeViewingLimit: ViewingLimit {
        ViewingLimit.active(for: model)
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
        smartOutput?.signals ?? []
    }

    private var activeRelaxations: [SmartRelaxationFfi] {
        smartOutput?.relaxations ?? []
    }

    private var isSemanticMode: Bool {
        if activePivot != nil { return true }
        guard let kind = smartOutput?.intentKind else { return false }
        return kind == "semanticVibe" || kind == "filterBrowse" || kind == "pivotLike"
    }

    private var hitById: [String: SmartHitFfi] {
        var map: [String: SmartHitFfi] = [:]
        for h in smartHits { map[h.card.id] = h }
        for h in smartNeighbors where map[h.card.id] == nil { map[h.card.id] = h }
        return map
    }

    private func upgradedCard(_ hit: SmartHitFfi) -> Card {
        if let hydrated = hydratedById[hit.card.id] { return hydrated }
        if let live = results?.movies.first(where: { $0.id == hit.card.id })
            ?? results?.series.first(where: { $0.id == hit.card.id }) {
            return live
        }
        return hit.card
    }

    private var animeIdSet: Set<String> {
        Set(animeResults.map(\.id))
    }

    private var filteredMovies: [Card] {
        if let out = smartOutput, !out.shouldFetchLiveText || results == nil {
            return smartHits.filter { $0.mediaType == "movie" }.map(upgradedCard)
        }
        return (results?.movies ?? []).filter { !animeIdSet.contains($0.id) }
    }

    private var filteredSeries: [Card] {
        if let out = smartOutput, !out.shouldFetchLiveText || results == nil {
            return smartHits.filter { $0.mediaType == "series" }.map(upgradedCard)
        }
        return (results?.series ?? []).filter { !animeIdSet.contains($0.id) }
    }

    private var filteredAnime: [AnimeCard] {
        animeResults
    }

    private var filteredPeople: [PersonResult] {
        results?.people ?? []
    }

    private var topInterleaved: [Card] {
        var out: [Card] = []
        var seen = Set<String>()
        // In local semantic/filter/pivot/fuzzy mode, strictly preserve Rust ranking with zero reordering.
        if let outV2 = smartOutput, !outV2.shouldFetchLiveText || results == nil {
            for hit in smartHits {
                let card = upgradedCard(hit)
                if seen.insert(card.id).inserted { out.append(card) }
            }
            return out
        }
        // Navigational mode: pin confirmed ExactTitle/FuzzyTitle anchor #1, then interleave live results.
        if let anchorId = smartOutput?.anchorId,
           let anchor = smartHits.first(where: { $0.card.id == anchorId }) {
            let card = upgradedCard(anchor)
            if seen.insert(card.id).inserted { out.append(card) }
        }
        let s = filteredSeries
        let m = filteredMovies
        for i in 0..<max(s.count, m.count) {
            if i < s.count, seen.insert(s[i].id).inserted { out.append(s[i]) }
            if out.count >= 24 { break }
            if i < m.count, seen.insert(m[i].id).inserted { out.append(m[i]) }
            if out.count >= 24 { break }
        }
        for hit in smartHits {
            let card = upgradedCard(hit)
            if seen.insert(card.id).inserted { out.append(card) }
            if out.count >= 24 { break }
        }
        return out
    }

    private var availableScopes: [ResultScope] {
        var opts: [ResultScope] = [.all]
        if !filteredMovies.isEmpty { opts.append(.movies) }
        if !filteredSeries.isEmpty { opts.append(.series) }
        if !filteredAnime.isEmpty { opts.append(.anime) }
        if !filteredPeople.isEmpty { opts.append(.people) }
        return opts
    }

    static func resolveEffectiveScope(selected: ResultScope, available: [ResultScope]) -> ResultScope {
        available.contains(selected) ? selected : .all
    }

    private var effectiveScope: ResultScope {
        Self.resolveEffectiveScope(selected: scope, available: availableScopes)
    }

    private var searching: Bool {
        searchingPhaseA || (searchingPhaseB && topInterleaved.isEmpty && filteredPeople.isEmpty)
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: PolarSpacing.lg) {
                if trimmedQuery.isEmpty && activePivot == nil {
                    idleContent
                } else if !hasActiveSearch {
                    PolarEmptyState(
                        icon: "magnifyingglass",
                        title: "Keep Typing",
                        message: "Type at least 2 letters to search shows, movies, anime, and people.",
                        compact: true
                    )
                    .padding(.top, 32)
                } else {
                    searchResultsContent
                }
            }
            .padding(.vertical, PolarSpacing.md)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Search")
        .navigationBarTitleDisplayMode(.large)
        .searchable(
            text: $query,
            placement: .navigationBarDrawer(displayMode: .always),
            prompt: activePivot?.anchorTitle.map { "Refine like \($0)…" } ?? "Titles, vibes, or describe a plot…"
        )
        .sheet(item: $selectedPerson, onDismiss: {
            if let card = pendingDrawerCard {
                pendingDrawerCard = nil
                drawer?.open(card: card)
            }
        }) { item in
            PersonDetailSheet(
                person: item.person,
                model: model,
                onSelectCard: { card in
                    pendingDrawerCard = card
                    selectedPerson = nil
                }
            )
            .presentationDetents([.large])
            .presentationDragIndicator(.visible)
            .preferredColorScheme(model.settings.resolvedColorScheme)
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
        }
        .onSubmit(of: .search) {
            if trimmedQuery.count >= SmartSearchHelpers.minLength(for: trimmedQuery) {
                model.recordSearch(trimmedQuery)
            }
        }
        .onChange(of: trimmedQuery) { oldVal, newVal in
            if oldVal != newVal {
                excludedSignalIDs = []
                scope = .all
            }
        }
        // Phase A: Instant local Rust `smartSearchV2` (65ms debounce) — paints results immediately without waiting for network!
        .task(id: "\(trimmedQuery)|\(excludedSignalIDs.joined(separator: ","))|\(activePivot?.anchorId ?? "")|\(retryNonce)|\(model.accountStatus.activeProfileId ?? "")|\(activeViewingLimit.cacheKey)") {
            let trimmed = trimmedQuery
            let viewing = activeViewingLimit
            guard hasActiveSearch else {
                committedQuery = ""
                results = nil
                smartOutput = nil
                hydratedById = [:]
                animeResults = []
                searchError = nil
                searchingPhaseA = false
                searchingPhaseB = false
                scope = .all
                excludedSignalIDs = []
                return
            }

            searchingPhaseA = true
            searchError = nil
            if excludedSignalIDs.isEmpty && activePivot == nil {
                try? await Task.sleep(for: .milliseconds(65))
            }
            guard !Task.isCancelled, let client = model.client else { return }

            committedQuery = trimmed
            let pivotReq = activePivot.map {
                SmartPivotInput(anchorId: $0.anchorId, anchorTitle: $0.anchorTitle, modifier: trimmed)
            }
            let req = SmartSearchRequestFfi(
                query: trimmed,
                limit: 36,
                excludeSignals: excludedSignalIDs,
                allowAnime: true,
                certMax: viewing.certMaxBucket,
                hideUnrated: viewing.hideUnrated,
                pivot: pivotReq
            )
            let out = await client.smartSearchV2(req: req)
            guard !Task.isCancelled else { return }

            ViewingLimitCertificationResolver.shared.seed(from: out.hits + out.neighbors)
            smartOutput = out
            searchingPhaseA = false

            // Phase B (non-blocking): intent-gated in-place hydration OR live text search.
            searchingPhaseB = true
            if !out.shouldFetchLiveText || activePivot != nil {
                // High-confidence local semantic/filter/pivot/fuzzy mode: hydrate visible IDs strictly in-place.
                results = nil
                animeResults = []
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
                    }
                }
                if !Task.isCancelled { searchingPhaseB = false }
            } else {
                // Navigational / Person / Low-confidence mode: fetch live TMDB + AniList after short coalesce.
                try? await Task.sleep(for: .milliseconds(150))
                guard !Task.isCancelled else { return }

                let excludeAnime = out.signals.contains { $0.kind == "media" && !$0.id.hasPrefix("media:anime") }
                async let mainSearch: Result<SearchResponse, Error> = {
                    do { return .success(try await client.search(query: trimmed)) }
                    catch { return .failure(error) }
                }()
                async let animeSearch: [AnimeCard] = {
                    guard !excludeAnime, out.intentKind != "person" else { return [] }
                    let filter = AnimeBrowseFilter(
                        search: trimmed,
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
                guard !Task.isCancelled else { return }

                let fetchedAnime = await ViewingLimitCertificationResolver.shared.filterAnime(
                    rawAnime,
                    limit: viewing,
                    client: client
                )
                guard !Task.isCancelled else { return }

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
                        guard !Task.isCancelled else { return }
                        results = SearchResponse(
                            movies: allowedMovies,
                            series: allowedSeries,
                            people: response.people
                        )
                    } else {
                        results = response
                    }
                    searchError = nil
                case .failure(let error):
                    if fetchedAnime.isEmpty && smartHits.isEmpty {
                        searchError = error.localizedDescription
                    } else {
                        results = SearchResponse(movies: [], series: [], people: [])
                        searchError = nil
                    }
                }
                animeResults = fetchedAnime
                searchingPhaseB = false
            }
        }
        .task(id: "\(model.indexSource)|\(model.accountStatus.activeProfileId ?? "")|\(activeViewingLimit.cacheKey)") {
            await loadTrendingPicks()
        }
    }

    // MARK: Breathable Netflix Idle State (Recent + Understated Genre Pills + Popular & Trending List)

    @ViewBuilder
    private var idleContent: some View {
        if !model.recentSearches.isEmpty {
            VStack(alignment: .leading, spacing: PolarSpacing.xs) {
                HStack {
                    Text("Recent")
                        .font(.polar(.headline, weight: .bold))
                        .foregroundStyle(PolarColors.ink)
                    Spacer()
                    Button("Clear") {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            model.clearRecentSearches()
                        }
                    }
                    .font(.polar(.subheadline, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
                }
                .padding(.horizontal, PolarSpacing.md)

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: PolarSpacing.xs) {
                        ForEach(model.recentSearches, id: \.self) { recent in
                            HStack(spacing: 4) {
                                Button {
                                    query = recent
                                } label: {
                                    Text(recent)
                                        .font(.polar(.subheadline, weight: .medium))
                                        .foregroundStyle(PolarColors.ink)
                                        .lineLimit(1)
                                        .padding(.leading, 14)
                                        .padding(.vertical, 9)
                                }
                                .buttonStyle(.plain)

                                Button {
                                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                        model.removeRecentSearch(recent)
                                    }
                                } label: {
                                    Image(systemName: "xmark")
                                        .font(.polar(.caption2, weight: .bold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .frame(width: 34, height: 42)
                                        .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel("Remove \(recent) from recent searches")
                            }
                            .frame(minHeight: 44)
                            .padding(.trailing, 4)
                            .background(PolarColors.surfaceElevated, in: Capsule())
                            .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.5))
                        }
                    }
                    .padding(.horizontal, PolarSpacing.md)
                }
            }
        }

        // Vibe Prompts row (one-tap natural language discovery)
        VStack(alignment: .leading, spacing: PolarSpacing.xs) {
            Text("Try Searching by Vibe")
                .font(.polar(.headline, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, PolarSpacing.md)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(SmartSearchHelpers.vibePrompts, id: \.self) { prompt in
                        Button {
                            activePivot = nil
                            query = prompt
                        } label: {
                            Text(prompt)
                                .font(.polar(.subheadline, weight: .medium))
                                .foregroundStyle(PolarColors.ink)
                                .padding(.horizontal, 14)
                                .frame(minHeight: 40)
                                .background(PolarColors.surfaceElevated, in: Capsule())
                                .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.5))
                        }
                        .buttonStyle(PolarPressStyle())
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }

        // Single clean horizontal row of understated genre pills pushing into the Netflix Genre Section page
        VStack(alignment: .leading, spacing: PolarSpacing.xs) {
            Text("Genres")
                .font(.polar(.headline, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, PolarSpacing.md)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(Self.quickGenres, id: \.self) { genre in
                        NavigationLink(
                            value: CatalogDestination(
                                title: genre,
                                contentType: "movie",
                                catalogId: "popular",
                                genre: genre
                            )
                        ) {
                            Text(genre)
                                .font(.polar(.subheadline, weight: .medium))
                                .foregroundStyle(PolarColors.ink)
                                .padding(.horizontal, 16)
                                .frame(minHeight: 40)
                                .background(PolarColors.surfaceElevated, in: Capsule())
                                .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.5))
                        }
                        .buttonStyle(PolarPressStyle())
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }

        // Primary Netflix idle experience: spacious vertical Popular & Trending rows
        VStack(alignment: .leading, spacing: PolarSpacing.sm) {
            Text("Popular & Trending")
                .font(.polar(.title3, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, PolarSpacing.md)

            if loadingTrending && trendingPicks.isEmpty {
                VStack(spacing: 12) {
                    ForEach(0..<6, id: \.self) { _ in
                        HStack(spacing: 14) {
                            PolarSkeleton(cornerRadius: 8)
                                .frame(width: 128, height: 72)
                            VStack(alignment: .leading, spacing: 6) {
                                PolarSkeleton(cornerRadius: 4)
                                    .frame(width: 150, height: 15)
                                PolarSkeleton(cornerRadius: 4)
                                    .frame(width: 84, height: 12)
                            }
                            Spacer()
                        }
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            } else {
                LazyVStack(spacing: 12) {
                    ForEach(trendingPicks, id: \.id) { card in
                        trendingRow(card)
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }
    }

    private func trendingRow(_ card: Card) -> some View {
        let artURL = card.background ?? card.poster
        let subtitle: String = {
            let kindLabel = card.kind == "series" ? "Show" : "Movie"
            if let year = card.releaseInfo, !year.isEmpty {
                return "\(kindLabel) · \(year)"
            }
            return kindLabel
        }()

        return HStack(spacing: 14) {
            TitleDrawerButton(card: card, imageURL: artURL, cornerRadius: 8) {
                HStack(spacing: 14) {
                    PolarImage(url: artURL, maxPixelSize: 360)
                        .frame(width: 128, height: 72)
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                        )

                    VStack(alignment: .leading, spacing: 4) {
                        Text(card.name)
                            .font(.polar(15, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                        Text(subtitle)
                            .font(.polar(12))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .monospacedDigit()
                            .lineLimit(1)
                    }

                    Spacer(minLength: 4)
                }
                .contentShape(Rectangle())
            }
            .accessibilityLabel(cardAccessibilityLabel(card))
            .simultaneousGesture(TapGesture().onEnded {
                dismissKeyboard()
            })

            Button {
                dismissKeyboard()
                Task { await quickPlay(card) }
            } label: {
                Group {
                    if quickPlayingId == card.id {
                        ProgressView()
                            .controlSize(.small)
                    } else {
                        Image(systemName: "play.circle")
                            .font(.system(size: 28, weight: .light))
                            .foregroundStyle(PolarColors.ink.opacity(0.86))
                    }
                }
                .frame(width: 44, height: 44)
                .contentShape(Circle())
            }
            .buttonStyle(PosterPressStyle())
            .disabled(quickPlayingId != nil)
            .accessibilityLabel("Play \(card.name)")
        }
        .contextMenu {
            CardContextMenu(
                card: card,
                model: model,
                onQuickPlay: { Task { await quickPlay(card) } }
            )
        }
    }

    // MARK: Search Results

    @ViewBuilder
    private var searchResultsContent: some View {
        // Inline typo correction ("Showing results for Attack on Titan")
        if let corrected = smartOutput?.correctedTitle, !corrected.isEmpty {
            HStack(spacing: 4) {
                Text("Showing results for")
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                Button(corrected) {
                    activePivot = nil
                    query = corrected
                }
                .font(.polar(.subheadline, weight: .semibold))
                .foregroundStyle(PolarColors.ink)
            }
            .padding(.horizontal, PolarSpacing.md)
        }

        // Interactive Rust-authoritative intent signal pills (clicking × re-queries Rust < 5ms)
        if !activeSignals.isEmpty || activePivot != nil {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    if let pivot = activePivot, !activeSignals.contains(where: { $0.kind == "pivot" }) {
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.quick) { activePivot = nil }
                        } label: {
                            HStack(spacing: 6) {
                                Text("Like: \(pivot.anchorTitle ?? "Title")")
                                    .font(.polar(.caption, weight: .semibold))
                                Image(systemName: "xmark")
                                    .font(.polar(9, weight: .bold))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                            .foregroundStyle(PolarColors.ink)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(PolarColors.accent.opacity(0.22), in: Capsule())
                            .overlay(Capsule().strokeBorder(PolarColors.accent.opacity(0.5), lineWidth: 0.75))
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(PolarPressStyle())
                    }
                    ForEach(activeSignals, id: \.id) { sig in
                        Button {
                            guard sig.removable else { return }
                            withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                if sig.id.hasPrefix("pivot:"), activePivot != nil {
                                    activePivot = nil
                                } else if !excludedSignalIDs.contains(sig.id) {
                                    excludedSignalIDs.append(sig.id)
                                }
                            }
                        } label: {
                            HStack(spacing: 6) {
                                Text(sig.label)
                                    .font(.polar(.caption, weight: .semibold))
                                if sig.removable {
                                    Image(systemName: "xmark")
                                        .font(.polar(9, weight: .bold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                            }
                            .foregroundStyle(PolarColors.ink)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(
                                sig.kind == "exclude"
                                    ? Color.red.opacity(0.14)
                                    : (sig.kind == "tone" || sig.kind == "pivot")
                                        ? PolarColors.accent.opacity(0.18)
                                        : PolarColors.surfaceElevated,
                                in: Capsule()
                            )
                            .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(PolarPressStyle())
                        .disabled(!sig.removable)
                        .accessibilityLabel(sig.removable ? "Remove \(sig.label) filter" : sig.label)
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }

        // Clean plain scope filter pills (All | Movies | Series | Anime | People)
        if availableScopes.count > 2 {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(availableScopes, id: \.self) { entry in
                        let selected = effectiveScope == entry
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                scope = entry
                            }
                        } label: {
                            Text(entry.rawValue)
                                .font(.polar(.subheadline, weight: selected ? .semibold : .medium))
                                .foregroundStyle(selected ? PolarColors.pillInk : PolarColors.inkSecondary)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 9)
                                .background(selected ? PolarColors.pillLight : PolarColors.surfaceElevated, in: Capsule())
                                .overlay(
                                    Capsule()
                                        .strokeBorder(selected ? Color.clear : PolarColors.hairline, lineWidth: 0.5)
                                )
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(PolarPressStyle())
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
                .padding(.horizontal, 12)
            }
            .sensoryFeedback(.selection, trigger: scope)
        }

        if let searchError, topInterleaved.isEmpty && animeResults.isEmpty {
            PolarErrorState(
                title: "Search Unavailable",
                message: searchError,
                icon: "wifi.exclamationmark",
                isRetrying: searching,
                onRetry: {
                    retryNonce += 1
                }
            )
            .padding(.top, 28)
        } else if searching && topInterleaved.isEmpty && animeResults.isEmpty {
            searchSkeletonView
        } else {
            let hasAny = !topInterleaved.isEmpty || !filteredMovies.isEmpty || !filteredSeries.isEmpty || !filteredAnime.isEmpty || !filteredPeople.isEmpty
            if !hasAny && !searching {
                VStack(spacing: PolarSpacing.lg) {
                    PolarEmptyState(
                        icon: "magnifyingglass",
                        title: "No Results for “\(trimmedQuery.isEmpty ? (activePivot?.anchorTitle ?? "") : trimmedQuery)”",
                        message: activeRelaxations.isEmpty
                            ? "Try searching for another title, mood, or plot description."
                            : "Try relaxing a constraint below:",
                        compact: true
                    )
                    .padding(.top, 12)

                    if !activeRelaxations.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                ForEach(activeRelaxations, id: \.dropSignalId) { rel in
                                    Button(rel.label) {
                                        if !excludedSignalIDs.contains(rel.dropSignalId) {
                                            excludedSignalIDs.append(rel.dropSignalId)
                                        }
                                    }
                                    .font(.polar(.caption, weight: .semibold))
                                    .foregroundStyle(PolarColors.ink)
                                    .padding(.horizontal, 14)
                                    .frame(minHeight: 40)
                                    .background(PolarColors.surfaceElevated, in: Capsule())
                                    .overlay(Capsule().strokeBorder(PolarColors.accent.opacity(0.45), lineWidth: 0.75))
                                }
                            }
                            .padding(.horizontal, PolarSpacing.md)
                        }
                    }

                    if !trendingPicks.isEmpty {
                        horizontalCardShelf("Trending Right Now", cards: trendingPicks, onSeeAll: nil)
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: PolarSpacing.lg) {
                    switch effectiveScope {
                    case .all:
                        if !filteredPeople.isEmpty && smartOutput?.intentKind == "person" {
                            peopleSection(filteredPeople)
                        }
                        if !topInterleaved.isEmpty {
                            let title = activePivot?.anchorTitle.map { "Similar to \($0)" } ?? "Top Results"
                            if isSemanticMode {
                                semanticGridSection(title, cards: topInterleaved)
                            } else {
                                horizontalCardShelf(title, cards: topInterleaved, onSeeAll: nil)
                            }
                        }
                        if !isSemanticMode {
                            if !filteredSeries.isEmpty {
                                horizontalCardShelf(
                                    "Series",
                                    cards: filteredSeries,
                                    onSeeAll: filteredSeries.count > 6 ? { scope = .series } : nil
                                )
                            }
                            if !filteredMovies.isEmpty {
                                horizontalCardShelf(
                                    "Movies",
                                    cards: filteredMovies,
                                    onSeeAll: filteredMovies.count > 6 ? { scope = .movies } : nil
                                )
                            }
                            if !filteredAnime.isEmpty {
                                animeShelf(
                                    title: "Anime",
                                    items: filteredAnime,
                                    onSeeAll: filteredAnime.count > 6 ? { scope = .anime } : nil
                                )
                            }
                        }
                        if !filteredPeople.isEmpty && smartOutput?.intentKind != "person" {
                            peopleSection(filteredPeople)
                        }
                        if !smartNeighbors.isEmpty,
                           let anchorTitle = smartOutput?.anchorTitle ?? smartOutput?.correctedTitle {
                            let anchorId = smartOutput?.anchorId
                            horizontalCardShelf(
                                "More Like \(anchorTitle)",
                                cards: smartNeighbors.map(upgradedCard),
                                onSeeAll: anchorId.map { aid in
                                    {
                                        activePivot = SmartPivotInput(anchorId: aid, anchorTitle: anchorTitle, modifier: "")
                                        query = ""
                                    }
                                }
                            )
                        }

                    case .movies:
                        gridCardSection("Movies", cards: filteredMovies)

                    case .series:
                        gridCardSection("Series", cards: filteredSeries)

                    case .anime:
                        animeGridSection("Anime", items: filteredAnime)

                    case .people:
                        peopleGridSection(filteredPeople)
                    }
                }
            }
        }
    }

    private func semanticGridSection(_ title: String, cards: [Card]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title)
                .font(.polar(19, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)

            LazyVGrid(columns: columns, spacing: 14) {
                ForEach(cards, id: \.id) { card in
                    let hit = hitById[card.id]
                    let sub = hit.map { SmartSearchHelpers.subtitle(for: $0, hydrated: hydratedById[card.id]) } ?? ""
                    let tags = hit.map { SmartSearchHelpers.reasons(for: $0, limit: 2) } ?? []
                    VStack(alignment: .leading, spacing: 4) {
                        TitleDrawerButton(card: card, imageURL: card.poster ?? card.background, cornerRadius: PolarRadii.poster) {
                            PosterCard(card: card, isSaved: model.isSaved(card.id))
                        }
                        .accessibilityLabel(cardAccessibilityLabel(card))
                        .simultaneousGesture(TapGesture().onEnded {
                            dismissKeyboard()
                            if !trimmedQuery.isEmpty { model.recordSearch(trimmedQuery) }
                        })
                        .contextMenu {
                            CardContextMenu(card: card, model: model)
                        }
                        Text(card.name)
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        if !sub.isEmpty {
                            Text(sub)
                                .font(.polar(.caption2))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                        }
                        if !tags.isEmpty {
                            Text(tags.joined(separator: " · "))
                                .font(.polar(10, weight: .medium))
                                .foregroundStyle(PolarColors.inkSecondary.opacity(0.85))
                                .lineLimit(1)
                        }
                    }
                }
            }
            .padding(.horizontal, 12)
        }
    }

    private var searchSkeletonView: some View {
        VStack(alignment: .leading, spacing: 20) {
            ForEach(0..<2, id: \.self) { _ in
                VStack(alignment: .leading, spacing: 10) {
                    PolarSkeleton(cornerRadius: 6)
                        .frame(width: 110, height: 20)
                        .padding(.horizontal, 12)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(0..<5, id: \.self) { _ in
                                PolarSkeleton(cornerRadius: PolarRadii.poster)
                                    .frame(width: cardStyle.posterWidth, height: cardStyle.posterWidth * 1.5)
                            }
                        }
                        .padding(.horizontal, 12)
                    }
                }
            }
        }
    }

    private func horizontalCardShelf(_ title: String, cards: [Card], onSeeAll: (() -> Void)?) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(title)
                    .font(.polar(19, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
                Spacer()
                if let onSeeAll {
                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) { onSeeAll() }
                    } label: {
                        HStack(spacing: 3) {
                            Text("See All")
                            Image(systemName: "chevron.right")
                                .font(.polar(.caption, weight: .semibold))
                        }
                        .font(.polar(.subheadline, weight: .medium))
                        .foregroundStyle(PolarColors.inkSecondary)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 12)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 8) {
                    ForEach(cards, id: \.id) { card in
                        TitleDrawerButton(card: card, imageURL: card.poster ?? card.background, cornerRadius: PolarRadii.poster) {
                            PosterCard(card: card, isSaved: model.isSaved(card.id))
                                .frame(width: cardStyle.posterWidth)
                        }
                        .accessibilityLabel(cardAccessibilityLabel(card))
                        .simultaneousGesture(TapGesture().onEnded {
                            dismissKeyboard()
                            model.recordSearch(trimmedQuery)
                        })
                        .contextMenu {
                            CardContextMenu(card: card, model: model)
                        }
                    }
                }
                .padding(.horizontal, 12)
            }
        }
    }

    private func gridCardSection(_ title: String, cards: [Card]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title)
                .font(.polar(19, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)

            LazyVGrid(columns: columns, spacing: 12) {
                ForEach(cards, id: \.id) { card in
                    TitleDrawerButton(card: card, imageURL: card.poster ?? card.background, cornerRadius: PolarRadii.poster) {
                        PosterCard(card: card, isSaved: model.isSaved(card.id))
                    }
                    .accessibilityLabel(cardAccessibilityLabel(card))
                    .simultaneousGesture(TapGesture().onEnded {
                        dismissKeyboard()
                        model.recordSearch(trimmedQuery)
                    })
                    .contextMenu {
                        CardContextMenu(card: card, model: model)
                    }
                }
            }
            .padding(.horizontal, 12)
        }
    }

    private func animeShelf(title: String, items: [AnimeCard], onSeeAll: (() -> Void)?) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(title)
                    .font(.polar(19, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
                Spacer()
                if let onSeeAll {
                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) { onSeeAll() }
                    } label: {
                        HStack(spacing: 3) {
                            Text("See All")
                            Image(systemName: "chevron.right")
                                .font(.polar(.caption, weight: .semibold))
                        }
                        .font(.polar(.subheadline, weight: .medium))
                        .foregroundStyle(PolarColors.inkSecondary)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 12)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 8) {
                    ForEach(items, id: \.id) { item in
                        TitleDrawerButton(card: item.asCard, anime: item, imageURL: item.poster ?? item.background, cornerRadius: PolarRadii.poster) {
                            PosterCard(card: item.asCard, isSaved: model.isSaved(item.id))
                                .frame(width: cardStyle.posterWidth)
                        }
                        .accessibilityLabel(cardAccessibilityLabel(item.asCard))
                        .simultaneousGesture(TapGesture().onEnded {
                            dismissKeyboard()
                            model.recordSearch(trimmedQuery)
                        })
                        .contextMenu {
                            CardContextMenu(card: item.asCard, model: model)
                        }
                    }
                }
                .padding(.horizontal, 12)
            }
        }
    }

    private func animeGridSection(_ title: String, items: [AnimeCard]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title)
                .font(.polar(19, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)

            LazyVGrid(columns: columns, spacing: 12) {
                ForEach(items, id: \.id) { item in
                    TitleDrawerButton(card: item.asCard, anime: item, imageURL: item.poster ?? item.background, cornerRadius: PolarRadii.poster) {
                        PosterCard(card: item.asCard, isSaved: model.isSaved(item.id))
                    }
                    .accessibilityLabel(cardAccessibilityLabel(item.asCard))
                    .simultaneousGesture(TapGesture().onEnded {
                        dismissKeyboard()
                        model.recordSearch(trimmedQuery)
                    })
                    .contextMenu {
                        CardContextMenu(card: item.asCard, model: model)
                    }
                }
            }
            .padding(.horizontal, 12)
        }
    }

    private func peopleSection(_ people: [PersonResult]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("People")
                .font(.polar(19, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: PolarSpacing.md) {
                    ForEach(people, id: \.id) { person in
                        personCard(person)
                    }
                }
                .padding(.horizontal, 12)
            }
        }
    }

    private func peopleGridSection(_ people: [PersonResult]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("People")
                .font(.polar(19, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 92), spacing: 14)], spacing: 16) {
                ForEach(people, id: \.id) { person in
                    personCard(person)
                }
            }
            .padding(.horizontal, 12)
        }
    }

    private func personCard(_ person: PersonResult) -> some View {
        Button {
            dismissKeyboard()
            model.recordSearch(trimmedQuery)
            selectedPerson = SelectedPersonItem(person: person)
        } label: {
            VStack(spacing: 6) {
                if let photo = person.photo, !photo.isEmpty {
                    PolarImage(url: photo, maxPixelSize: 220)
                        .frame(width: 74, height: 74)
                        .clipShape(Circle())
                        .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                } else {
                    ZStack {
                        Circle()
                            .fill(PolarColors.surfaceElevated)
                        Text(Self.initials(of: person.name))
                            .font(.polar(.headline, weight: .bold))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                    .frame(width: 74, height: 74)
                    .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                }

                Text(person.name)
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(2)
                    .multilineTextAlignment(.center)
                    .frame(width: 84)

                if let role = person.knownFor, !role.isEmpty {
                    Text(role)
                        .font(.polar(.caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                        .frame(width: 84)
                }
            }
        }
        .buttonStyle(PosterPressStyle())
        .accessibilityLabel(person.knownFor.map { "\(person.name), \($0)" } ?? person.name)
        .accessibilityHint("Opens filmography and biography for \(person.name)")
    }

    private func cardAccessibilityLabel(_ card: Card) -> String {
        var parts = [card.name]
        if let year = card.releaseInfo, !year.isEmpty { parts.append(year) }
        if let rating = card.rating, !rating.isEmpty { parts.append("Rating \(rating)") }
        return parts.joined(separator: ", ")
    }

    private func dismissKeyboard() {
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }

    private func quickPlay(_ card: Card) async {
        guard quickPlayingId == nil else { return }
        quickPlayingId = card.id
        defer { quickPlayingId = nil }
        quickPlayRequest = await polarQuickPlayRequest(for: card, model: model)
    }

    private static func initials(of name: String) -> String {
        let parts = name.split(whereSeparator: \.isWhitespace)
        let first = parts.first?.first.map(String.init) ?? ""
        let last = parts.count > 1 ? (parts.last?.first.map(String.init) ?? "") : ""
        let joined = (first + last).uppercased()
        return joined.isEmpty ? "?" : joined
    }

    private func loadTrendingPicks() async {
        guard let client = model.client else { return }
        let viewing = activeViewingLimit
        loadingTrending = trendingPicks.isEmpty
        async let s = try? client.catalog(kind: "series", id: "trending", skip: 0, genre: nil)
        async let m = try? client.catalog(kind: "movie", id: "trending", skip: 0, genre: nil)
        let sRaw = (await s ?? []).filter { $0.background != nil || $0.poster != nil }
        let mRaw = (await m ?? []).filter { $0.background != nil || $0.poster != nil }
        let sFiltered = await ViewingLimitCertificationResolver.shared.filterCards(sRaw, limit: viewing, client: client)
        let mFiltered = await ViewingLimitCertificationResolver.shared.filterCards(mRaw, limit: viewing, client: client)
        let sArr = Array(sFiltered.prefix(6))
        let mArr = Array(mFiltered.prefix(6))
        var out: [Card] = []
        var seen = Set<String>()
        for i in 0..<max(sArr.count, mArr.count) {
            if i < sArr.count, seen.insert(sArr[i].id).inserted { out.append(sArr[i]) }
            if i < mArr.count, seen.insert(mArr[i].id).inserted { out.append(mArr[i]) }
        }
        if !Task.isCancelled {
            trendingPicks = out
        }
        loadingTrending = false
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
    }

    enum KindFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case movie = "Movies"
        case series = "Series"
        var id: String { rawValue }
    }

    let person: PersonResult
    @Bindable var model: AppModel
    let onSelectCard: (Card) -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion

    @State private var details: PersonPageInfo?
    @State private var loading = true
    @State private var errorMessage: String?
    @State private var expandedBio = false
    @State private var department: CreditDepartment = .acting
    @State private var kindFilter: KindFilter = .all

    private var availableDepartments: [(dept: CreditDepartment, cards: [Card])] {
        guard let details else { return [] }
        var out: [(CreditDepartment, [Card])] = []
        if !details.acting.isEmpty { out.append((.acting, details.acting)) }
        if !details.directing.isEmpty { out.append((.directing, details.directing)) }
        if !details.writing.isEmpty { out.append((.writing, details.writing)) }
        return out
    }

    private var activeCards: [Card] {
        let base = availableDepartments.first(where: { $0.dept == department })?.cards
            ?? availableDepartments.first?.cards
            ?? []
        switch kindFilter {
        case .all: return base
        case .movie: return base.filter { $0.kind == "movie" }
        case .series: return base.filter { $0.kind == "series" }
        }
    }

    private var hasBothKindsInActiveDepartment: Bool {
        let base = availableDepartments.first(where: { $0.dept == department })?.cards
            ?? availableDepartments.first?.cards
            ?? []
        return base.contains(where: { $0.kind == "movie" }) && base.contains(where: { $0.kind == "series" })
    }

    private var knownForCards: [Card] {
        guard let firstDept = availableDepartments.first?.cards, firstDept.count > 6 else { return [] }
        return Array(firstDept.prefix(8))
    }

    private var roleMap: [String: PersonRoleInfo] {
        guard let details else { return [:] }
        let key = (availableDepartments.first(where: { $0.dept == department })?.dept ?? .acting).roleListKey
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

                    if loading {
                        loadingSkeleton
                    } else if let errorMessage {
                        PolarErrorState(
                            title: "Couldn't Load Profile",
                            message: errorMessage,
                            icon: "wifi.exclamationmark",
                            isRetrying: loading,
                            onRetry: {
                                Task { await loadPerson() }
                            }
                        )
                        .padding(.top, 16)
                    } else if let details {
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
                                title: "No Credits Found",
                                message: "No titles to show for \(details.name).",
                                compact: true
                            )
                            .padding(.top, 12)
                        }
                    }
                }
                .padding(.vertical, PolarSpacing.md)
            }
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle(details?.name ?? person.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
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
            let photoURL = details?.photo ?? person.photo
            if let photoURL, !photoURL.isEmpty {
                PolarImage(url: photoURL, maxPixelSize: 320)
                    .frame(width: 88, height: 88)
                    .clipShape(Circle())
                    .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 1))
            } else {
                ZStack {
                    Circle().fill(PolarColors.surfaceElevated)
                    Text(initials(details?.name ?? person.name))
                        .font(.polar(.title2, weight: .bold))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                .frame(width: 88, height: 88)
                .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 1))
            }

            VStack(alignment: .leading, spacing: 4) {
                Text(details?.name ?? person.name)
                    .font(.polar(.title2, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
                if let known = details?.knownFor ?? person.knownFor, !known.isEmpty {
                    Text(known)
                        .font(.polar(.subheadline, weight: .medium))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, PolarSpacing.md)
    }

    private func bioSection(_ bio: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Biography")
                .font(.polar(.headline, weight: .bold))
                .foregroundStyle(PolarColors.ink)
            Text(bio)
                .font(.polar(.subheadline))
                .foregroundStyle(PolarColors.inkSecondary)
                .lineLimit(expandedBio ? nil : 4)
            if bio.count > 180 {
                Button(expandedBio ? "Show Less" : "Read More") {
                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                        expandedBio.toggle()
                    }
                }
                .font(.polar(.caption, weight: .semibold))
                .foregroundStyle(PolarColors.ink)
            }
        }
        .padding(.horizontal, PolarSpacing.md)
    }

    @ViewBuilder
    private func factsCard(_ info: PersonPageInfo) -> some View {
        let rows: [(String, String)] = [
            info.born.flatMap { $0.isEmpty ? nil : ("Born", $0) },
            info.died.flatMap { $0.isEmpty ? nil : ("Died", $0) },
            info.birthplace.flatMap { $0.isEmpty ? nil : ("Birthplace", $0) },
        ].compactMap { $0 }

        if !rows.isEmpty {
            VStack(spacing: 8) {
                ForEach(rows, id: \.0) { label, value in
                    HStack(alignment: .top) {
                        Text(label)
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(PolarColors.inkTertiary)
                            .frame(width: 82, alignment: .leading)
                        Text(value)
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.ink)
                        Spacer()
                    }
                }
            }
            .padding(12)
            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
            )
            .padding(.horizontal, PolarSpacing.md)
        }
    }

    private var knownForSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Known For")
                .font(.polar(19, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 8) {
                    ForEach(knownForCards, id: \.id) { card in
                        Button {
                            onSelectCard(card)
                        } label: {
                            PosterCard(card: card, isSaved: model.isSaved(card.id))
                                .frame(width: cardStyle.posterWidth)
                        }
                        .buttonStyle(PosterPressStyle())
                        .accessibilityLabel(card.name)
                        .contextMenu {
                            CardContextMenu(card: card, model: model)
                        }
                    }
                }
                .padding(.horizontal, 12)
            }
        }
    }

    private var creditsSection: some View {
        let roles = roleMap
        return VStack(alignment: .leading, spacing: 10) {
            Text("Credits")
                .font(.polar(19, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)

            if availableDepartments.count > 1 || hasBothKindsInActiveDepartment {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        if availableDepartments.count > 1 {
                            ForEach(availableDepartments, id: \.dept) { entry in
                                let selected = entry.dept == department
                                Button {
                                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                        department = entry.dept
                                        kindFilter = .all
                                    }
                                } label: {
                                    Text(entry.dept.rawValue)
                                        .font(.polar(.caption, weight: selected ? .bold : .medium))
                                        .foregroundStyle(selected ? PolarColors.pillInk : PolarColors.inkSecondary)
                                        .padding(.horizontal, 12)
                                        .padding(.vertical, 8)
                                        .background(selected ? PolarColors.pillLight : PolarColors.surfaceElevated, in: Capsule())
                                        .overlay(
                                            Capsule()
                                                .strokeBorder(selected ? Color.clear : PolarColors.hairline, lineWidth: 0.5)
                                        )
                                        .frame(minHeight: 44)
                                        .contentShape(Rectangle())
                                }
                                .buttonStyle(PolarPressStyle())
                            }
                        }

                        if hasBothKindsInActiveDepartment {
                            ForEach(KindFilter.allCases) { k in
                                let selected = kindFilter == k
                                Button {
                                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                        kindFilter = k
                                    }
                                } label: {
                                    Text(k.rawValue)
                                        .font(.polar(.caption, weight: selected ? .bold : .medium))
                                        .foregroundStyle(selected ? PolarColors.ink : PolarColors.inkSecondary)
                                        .padding(.horizontal, 12)
                                        .padding(.vertical, 8)
                                        .background(selected ? PolarColors.fill3 : PolarColors.surfaceElevated, in: Capsule())
                                        .overlay(
                                            Capsule()
                                                .strokeBorder(selected ? PolarColors.hairlineStrong : PolarColors.hairline, lineWidth: 0.75)
                                        )
                                        .frame(minHeight: 44)
                                        .contentShape(Rectangle())
                                }
                                .buttonStyle(PolarPressStyle())
                            }
                        }
                    }
                    .padding(.horizontal, 12)
                }
            }

            LazyVStack(spacing: 8) {
                ForEach(activeCards, id: \.id) { card in
                    let role = roles[card.id]
                    Button {
                        onSelectCard(card)
                    } label: {
                        HStack(spacing: 12) {
                            PolarImage(url: card.poster ?? card.background, maxPixelSize: 180)
                                .frame(width: 44, height: 66)
                                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                                )

                            VStack(alignment: .leading, spacing: 3) {
                                Text(card.name)
                                    .font(.polar(.subheadline, weight: .semibold))
                                    .foregroundStyle(PolarColors.ink)
                                    .lineLimit(1)

                                if let roleName = role?.name, !roleName.isEmpty {
                                    Text(roleDetail(name: roleName, episodes: role?.episodes))
                                        .font(.polar(.caption))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .lineLimit(1)
                                }

                                HStack(spacing: 6) {
                                    Text(card.kind == "series" ? "Series" : "Movie")
                                    if let year = card.releaseInfo, !year.isEmpty {
                                        Text("·")
                                        Text(year).monospacedDigit()
                                    }
                                    if let rating = card.rating, !rating.isEmpty, model.settings.ratingsEnabled {
                                        Text("·")
                                        HStack(spacing: 2) {
                                            Image(systemName: "star.fill")
                                                .font(.polar(9))
                                                .foregroundStyle(PolarColors.imdbGold)
                                            Text(rating).monospacedDigit()
                                        }
                                    }
                                }
                                .font(.polar(.caption2))
                                .foregroundStyle(PolarColors.inkTertiary)
                            }
                            Spacer()
                            Image(systemName: "chevron.right")
                                .font(.polar(.caption, weight: .semibold))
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
                    .accessibilityLabel(card.name)
                    .contextMenu {
                        CardContextMenu(card: card, model: model)
                    }
                }
            }
            .padding(.horizontal, PolarSpacing.md)
        }
    }

    private var loadingSkeleton: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 8) {
                PolarSkeleton(cornerRadius: 6).frame(height: 14)
                PolarSkeleton(cornerRadius: 6).frame(height: 14)
                PolarSkeleton(cornerRadius: 6).frame(width: 210, height: 14)
            }
            .padding(.horizontal, PolarSpacing.md)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(0..<4, id: \.self) { _ in
                        PolarSkeleton(cornerRadius: PolarRadii.poster)
                            .frame(width: cardStyle.posterWidth, height: cardStyle.posterWidth * 1.5)
                    }
                }
                .padding(.horizontal, 12)
            }
        }
    }

    private func roleDetail(name: String, episodes: UInt32?) -> String {
        if let eps = episodes, eps > 0 {
            return "\(name) · \(eps) \(eps == 1 ? "episode" : "episodes")"
        }
        return name
    }

    private func initials(_ name: String) -> String {
        let parts = name.split(whereSeparator: \.isWhitespace)
        let first = parts.first?.first.map(String.init) ?? ""
        let last = parts.count > 1 ? (parts.last?.first.map(String.init) ?? "") : ""
        let joined = (first + last).uppercased()
        return joined.isEmpty ? "?" : joined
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
        } catch {
            if !Task.isCancelled {
                errorMessage = error.localizedDescription
            }
        }
        loading = false
    }
}
