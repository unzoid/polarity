import PolarKit
import SwiftUI

/// Route for pushing the tvOS Smart Search screen onto `NavigationStack`.
struct SearchPage: Hashable, Sendable {}

private struct SearchPersonTarget: Identifiable, Hashable {
    let person: PersonResult
    var id: UInt64 { person.id }
}

private struct SearchPromptEntry: Identifiable, Hashable {
    let id: String
    let label: String
    let query: String
    let isAnime: Bool
}

/// Native Apple TV cinema Smart Search screen (§6):
/// - Left column (`x = 68..552`, `width = 484`, static): underline-only `TVSearchField`,
///   on-screen `TVKeyboard` (ABC / QWERTY), and a borderless scrollable list of Recent / Genres &
///   Vibes (idle) or spelling / disambiguation / relaxation suggestions (active query).
/// - Right column (`x = 608..1852`, `width = 1244`): pinned filter tabs, plain-text detected signals
///   line, and results heading ABOVE a masked vertical `ScrollView` with `20pt` horizontal bleed
///   protecting the 5-column borderless `TVPosterGrid` (`208×312`, `rowSpacing: 52`) and circular
///   `124pt` People strip opening a full-screen `TVPanel` filmography grid.
struct SearchView: View {
    private enum MediaFilter: String, CaseIterable, Identifiable {
        case all
        case movies
        case shows
        case anime

        var id: String { rawValue }

        var title: String {
            switch self {
            case .all: return PolarL10n.string("apple_detail.filterAll", defaultValue: "All")
            case .movies: return L10n.Nav.movies
            case .shows: return L10n.Nav.shows
            case .anime: return L10n.Nav.anime
            }
        }
    }

    @EnvironmentObject private var library: Library
    @EnvironmentObject private var account: Account
    @EnvironmentObject private var router: TVRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var query = ""
    @State private var mediaFilter: MediaFilter = .all
    @State private var smartOutput: SmartSearchOutputFfi?
    @State private var liveResults: SearchResponse?
    @State private var hydratedById: [String: Card] = [:]
    @State private var excludedSignalIDs: [String] = []
    @State private var activePivot: SmartPivotInput?
    @State private var loadingPhaseA = false
    @State private var loadingLive = false
    @State private var searchGeneration = 0

    @State private var discoverSuggestions: [Card] = []
    @State private var selectedPerson: SearchPersonTarget?
    @State private var menuCard: Card?

    private static let leftColumnWidth: CGFloat = 484
    private static let columnGap: CGFloat = 56
    private static let rightColumnWidth: CGFloat = 1244
    private static let topContentOffset: CGFloat = 124
    private static let rightHorizontalBleed: CGFloat = 20
    private static let searchPosterSize = CGSize(width: 208, height: 312)
    private static let searchColumnSpacing: CGFloat = 22
    private static let searchRowSpacing: CGFloat = 52

    private static var genreAndVibePrompts: [SearchPromptEntry] {
        [
            SearchPromptEntry(
                id: "comedies",
                label: PolarL10n.string("apple_player.tvSearchGenreComedies", defaultValue: "Comedies"),
                query: "comedy",
                isAnime: false
            ),
            SearchPromptEntry(
                id: "action",
                label: PolarCatalogL10n.genreLabel("Action"),
                query: "action",
                isAnime: false
            ),
            SearchPromptEntry(
                id: "scifi",
                label: PolarCatalogL10n.genreLabel("Sci-Fi"),
                query: "sci-fi",
                isAnime: false
            ),
            SearchPromptEntry(
                id: "horror",
                label: PolarCatalogL10n.genreLabel("Horror"),
                query: "horror",
                isAnime: false
            ),
            SearchPromptEntry(
                id: "drama",
                label: PolarCatalogL10n.genreLabel("Drama"),
                query: "drama",
                isAnime: false
            ),
            SearchPromptEntry(
                id: "thriller",
                label: PolarCatalogL10n.genreLabel("Thriller"),
                query: "thriller",
                isAnime: false
            ),
            SearchPromptEntry(
                id: "documentaries",
                label: PolarL10n.string("apple_player.tvSearchGenreDocumentaries", defaultValue: "Documentaries"),
                query: "documentary",
                isAnime: false
            ),
            SearchPromptEntry(
                id: "anime",
                label: L10n.Nav.anime,
                query: "anime",
                isAnime: true
            ),
            SearchPromptEntry(
                id: "cozy",
                label: L10n.Browse.Search.chipCozy,
                query: "cozy",
                isAnime: false
            ),
            SearchPromptEntry(
                id: "slow-burn",
                label: PolarL10n.string("apple_player.tvSearchVibeSlowBurn", defaultValue: "Slow burn"),
                query: "slow burn",
                isAnime: false
            ),
            SearchPromptEntry(
                id: "not-scary",
                label: L10n.Browse.Search.chipNotScary,
                query: "not scary",
                isAnime: false
            ),
        ]
    }

    private var visiblePrompts: [SearchPromptEntry] {
        library.showAnimeTab
            ? Self.genreAndVibePrompts
            : Self.genreAndVibePrompts.filter { !$0.isAnime }
    }

    private var visibleMediaFilters: [MediaFilter] {
        library.showAnimeTab ? MediaFilter.allCases : [.all, .movies, .shows]
    }

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var hasQuery: Bool {
        activePivot != nil || trimmedQuery.count >= 2
    }

    private var searchPrompt: String {
        if let anchor = activePivot?.anchorTitle, !anchor.isEmpty {
            return L10n.Browse.Search.placeholderRefineShort(title: anchor)
        }
        return L10n.Nav.search
    }

    private var activeProfile: AccountProfile? {
        if case let .watching(profile?) = account.state {
            return profile
        }
        guard let status = library.client?.accountStatus(),
              let activeId = status.activeProfileId else { return nil }
        return status.profiles.first(where: { $0.id == activeId })
    }

    private var searchTaskId: String {
        let profile = activeProfile
        let limitPart = profile?.viewingLimit.map(String.init) ?? ""
        let unratedPart = profile?.hideUnrated == true ? "1" : "0"
        return "\(trimmedQuery)|\(excludedSignalIDs.joined(separator: ","))|\(activePivot?.anchorId ?? "")|\(profile?.id ?? ""):\(limitPart):\(unratedPart):\(library.showAnimeTab ? 1 : 0)"
    }

    private var isOverlayPresented: Bool {
        selectedPerson != nil || menuCard != nil
    }

    private var isLoadingResults: Bool {
        hasQuery && (loadingPhaseA || loadingLive) && displayedCards.isEmpty && displayedPeople.isEmpty
    }

    private var signalsSummaryLine: String? {
        guard hasQuery else { return nil }
        var labels: [String] = []
        var seen: Set<String> = []

        if let pivotTitle = activePivot?.anchorTitle?.trimmingCharacters(in: .whitespacesAndNewlines),
           !pivotTitle.isEmpty {
            let formatted = L10n.Browse.Search.likePivot(title: pivotTitle)
            if seen.insert(formatted.lowercased()).inserted {
                labels.append(formatted)
            }
        }

        for sig in smartOutput?.signals ?? [] {
            let clean = sig.label.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !clean.isEmpty else { continue }
            if seen.insert(clean.lowercased()).inserted {
                labels.append(clean)
            }
        }

        return labels.isEmpty ? nil : labels.joined(separator: " · ")
    }

    private var resultsHeading: String {
        guard hasQuery else {
            return PolarL10n.string("browse.popular", defaultValue: "Popular")
        }
        if let anchor = activePivot?.anchorTitle, !anchor.isEmpty {
            return L10n.Browse.Search.similarTo(title: anchor)
        }
        if let corrected = smartOutput?.correctedTitle,
           !corrected.isEmpty,
           corrected.caseInsensitiveCompare(trimmedQuery) != .orderedSame {
            return "\(L10n.Browse.Search.showingResultsFor) “\(corrected)”"
        }
        return L10n.Browse.Search.topResults
    }

    private var displayedCards: [Card] {
        guard hasQuery else {
            let source = !discoverSuggestions.isEmpty
                ? discoverSuggestions
                : (library.rows.first?.cards ?? [])
            var seen: Set<String> = []
            var resolved: [Card] = []
            for card in source {
                let upgradedCard = library.resolvedCard(for: card)
                if seen.insert(upgradedCard.id).inserted {
                    resolved.append(upgradedCard)
                }
                if resolved.count >= 25 { break }
            }
            return resolved
        }

        var seen: Set<String> = []
        var merged: [Card] = []

        for hit in smartOutput?.hits ?? [] {
            let isAnime = isAnimeHit(hit)
            guard matchesMediaFilter(kind: hit.card.kind, isAnime: isAnime) else { continue }
            let card = upgraded(hit)
            if seen.insert(card.id).inserted {
                merged.append(card)
            }
        }

        if let live = liveResults {
            let shouldMergeLive = (smartOutput?.shouldFetchLiveText ?? true) || merged.isEmpty
            if shouldMergeLive {
                for card in live.movies + live.series {
                    let isAnime = Self.isAnimeCard(card)
                    guard matchesMediaFilter(kind: card.kind, isAnime: isAnime) else { continue }
                    let resolved = library.resolvedCard(for: card)
                    if seen.insert(resolved.id).inserted {
                        merged.append(resolved)
                    }
                }
            }
        }

        return merged
    }

    private var displayedPeople: [PersonResult] {
        guard hasQuery, mediaFilter == .all, let people = liveResults?.people else { return [] }
        return Array(people.prefix(16))
    }

    private var neighborCards: [Card] {
        guard hasQuery, let neighbors = smartOutput?.neighbors, !neighbors.isEmpty else { return [] }
        let primaryIDs = Set(displayedCards.map(\.id))
        var seen: Set<String> = primaryIDs
        var out: [Card] = []
        for hit in neighbors {
            let isAnime = isAnimeHit(hit)
            guard matchesMediaFilter(kind: hit.card.kind, isAnime: isAnime) else { continue }
            let card = upgraded(hit)
            if seen.insert(card.id).inserted {
                out.append(card)
            }
        }
        return out
    }

    private var neighborHeading: String? {
        guard !neighborCards.isEmpty,
              let anchor = smartOutput?.anchorTitle ?? smartOutput?.correctedTitle,
              !anchor.isEmpty else { return nil }
        return L10n.Browse.Search.moreLike(title: anchor)
    }

    private var activeSuggestions: [(id: String, title: String, action: () -> Void)] {
        guard hasQuery else { return [] }
        var rows: [(id: String, title: String, action: () -> Void)] = []

        if let corrected = smartOutput?.correctedTitle,
           !corrected.isEmpty,
           corrected.caseInsensitiveCompare(trimmedQuery) != .orderedSame {
            let label = PolarL10n.format(
                "apple_player.tvDidYouMean",
                defaultValue: "Did you mean “%1$@”?",
                corrected
            )
            rows.append((
                id: "correct:\(corrected)",
                title: label,
                action: {
                    applyQuery(corrected, recordRecent: true)
                }
            ))
        }

        if let disambigLabel = smartOutput?.disambiguationLabel,
           let disambigQuery = smartOutput?.disambiguationQuery,
           !disambigLabel.isEmpty,
           !disambigQuery.isEmpty {
            rows.append((
                id: "disambig:\(disambigQuery)",
                title: disambigLabel,
                action: {
                    applyQuery(disambigQuery, recordRecent: true)
                }
            ))
        }

        for rel in smartOutput?.relaxations ?? [] {
            rows.append((
                id: "relax:\(rel.dropSignalId)",
                title: rel.label,
                action: {
                    if !excludedSignalIDs.contains(rel.dropSignalId) {
                        excludedSignalIDs.append(rel.dropSignalId)
                    }
                }
            ))
        }

        return rows
    }

    // MARK: - Body

    var body: some View {
        ZStack {
            if !router.path.isEmpty {
                TVAmbientBackground(tint: library.ambientTint, washOpacity: 0.08)
            }

            HStack(alignment: .top, spacing: Self.columnGap) {
                leftColumn
                    .frame(width: Self.leftColumnWidth)
                    .padding(.top, Self.topContentOffset)
                    .focusSection()

                rightColumn
                    .frame(width: Self.rightColumnWidth)
                    .focusSection()
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(.horizontal, TVTheme.inset)
            .tvPanelBackdrop(isPresented: selectedPerson != nil, reduceMotion: reduceMotion)
            .focusDisabled(isOverlayPresented)

            if let target = selectedPerson {
                TVPanel(onDismiss: {
                    withAnimation(reduceMotion ? nil : TVTheme.panelOut) {
                        selectedPerson = nil
                    }
                }) {
                    TVSearchPersonPanel(
                        person: target.person,
                        onSelectCard: { card in
                            selectedPerson = nil
                            recordAndOpen(card)
                        },
                        onPlayCard: { card in
                            selectedPerson = nil
                            recordAndPlay(card)
                        }
                    )
                }
                .transition(TVPanel<EmptyView>.transition(reduceMotion: reduceMotion))
                .zIndex(20)
            }

            if let card = menuCard {
                TVOptionsMenu(
                    title: card.name,
                    actions: optionsActions(for: card),
                    onDismiss: {
                        withAnimation(reduceMotion ? nil : TVTheme.focus) {
                            menuCard = nil
                        }
                    }
                )
                .transition(TVOptionsMenu.transition(reduceMotion: reduceMotion))
                .zIndex(30)
            }
        }
        .ignoresSafeArea()
        .toolbar(.hidden, for: .navigationBar)
        .onChange(of: trimmedQuery) { oldVal, newVal in
            if oldVal != newVal {
                excludedSignalIDs = []
            }
        }
        .onChange(of: library.showAnimeTab) { _, enabled in
            if !enabled && mediaFilter == .anime {
                mediaFilter = .all
            }
        }
        .task(id: searchTaskId) {
            await performSearch()
        }
        .task {
            await loadDiscoverSuggestionsIfNeeded()
        }
    }

    // MARK: - Left Column (Field + Keyboard + Text List)

    private var leftColumn: some View {
        VStack(alignment: .leading, spacing: 12) {
            TVSearchField(
                text: $query,
                placeholder: searchPrompt,
                isActiveCaret: !isOverlayPresented,
                onSubmit: commitCurrentQuery
            )

            TVKeyboard(
                text: $query,
                maxLength: 120,
                onSubmit: commitCurrentQuery
            )

            leftTextList
                .padding(.top, 8)
        }
        .frame(maxHeight: .infinity, alignment: .topLeading)
    }

    private var leftTextList: some View {
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 4) {
                if hasQuery {
                    if !activeSuggestions.isEmpty {
                        ForEach(activeSuggestions, id: \.id) { item in
                            TVSearchTextRow(
                                title: item.title,
                                icon: "magnifyingglass",
                                action: item.action
                            )
                        }
                    }
                } else {
                    if !library.recentSearches.isEmpty {
                        HStack(alignment: .center, spacing: 12) {
                            Text(L10n.Browse.Search.recentHeading)
                                .font(.polar(19, weight: .semibold, relativeTo: .callout))
                                .foregroundStyle(TVTheme.ink3)
                                .padding(.leading, 16)

                            Spacer(minLength: 8)

                            TVSearchSmallActionButton(title: L10n.Common.clear) {
                                library.clearRecentSearches()
                            }
                        }
                        .padding(.bottom, 4)

                        ForEach(library.recentSearches, id: \.self) { recent in
                            TVSearchTextRow(
                                title: recent,
                                icon: "clock",
                                action: {
                                    applyQuery(recent, recordRecent: true)
                                }
                            )
                        }
                    }

                    Text(L10n.Browse.genres)
                        .font(.polar(19, weight: .semibold, relativeTo: .callout))
                        .foregroundStyle(TVTheme.ink3)
                        .padding(.leading, 16)
                        .padding(.top, library.recentSearches.isEmpty ? 4 : 18)
                        .padding(.bottom, 4)

                    ForEach(visiblePrompts) { prompt in
                        TVSearchTextRow(
                            title: prompt.label,
                            icon: nil,
                            action: {
                                applyQuery(prompt.query, recordRecent: false)
                            }
                        )
                    }
                }
            }
            .padding(.horizontal, 6)
            .padding(.top, 4)
            .padding(.bottom, 20)
        }
        .scrollClipDisabled()
        .contentMargins(.bottom, 52, for: .scrollContent)
        .mask {
            VStack(spacing: 0) {
                Color.black
                LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom)
                    .frame(height: 32)
            }
        }
        .focusSection()
    }

    // MARK: - Right Column (Pinned Header + Masked 5-Col Poster Grid + People)

    private var rightColumn: some View {
        let isEmptyQueryResult = hasQuery && !isLoadingResults && displayedCards.isEmpty && displayedPeople.isEmpty

        return VStack(alignment: .leading, spacing: 0) {
            if hasQuery {
                filterTabRow
                    .padding(.horizontal, Self.rightHorizontalBleed)
                    .padding(.bottom, signalsSummaryLine == nil ? 18 : 10)

                if let signalsLine = signalsSummaryLine {
                    Text(signalsLine)
                        .font(.polar(19, weight: .regular, relativeTo: .callout))
                        .foregroundStyle(TVTheme.ink3)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .allowsHitTesting(false)
                        .padding(.horizontal, Self.rightHorizontalBleed)
                        .padding(.bottom, 14)
                }
            }

            if isEmptyQueryResult {
                emptyResultsState
                    .padding(.horizontal, Self.rightHorizontalBleed)
                Spacer(minLength: 0)
            } else {
                Text(resultsHeading)
                    .font(TVTheme.railTitleFont)
                    .foregroundStyle(TVTheme.ink)
                    .lineLimit(1)
                    .padding(.horizontal, Self.rightHorizontalBleed)
                    .accessibilityAddTraits(.isHeader)

                ScrollViewReader { scrollProxy in
                    ScrollView(.vertical, showsIndicators: false) {
                        VStack(alignment: .leading, spacing: 0) {
                            Color.clear
                                .frame(height: 1)
                                .id("search-results-top")

                            if isLoadingResults {
                                skeletonGrid
                                    .padding(.top, 14)
                            } else if !displayedCards.isEmpty {
                                TVPosterGrid(
                                    cards: displayedCards,
                                    columns: 5,
                                    posterSize: Self.searchPosterSize,
                                    columnSpacing: Self.searchColumnSpacing,
                                    rowSpacing: Self.searchRowSpacing,
                                    onSelect: { card in
                                        recordAndOpen(card)
                                    },
                                    onPlay: { card in
                                        recordAndPlay(card)
                                    },
                                    onOpenMenu: { card in
                                        withAnimation(reduceMotion ? nil : TVTheme.focus) {
                                            menuCard = card
                                        }
                                    },
                                    onFocusCard: { card in
                                        library.updateAmbientTint(for: card)
                                    }
                                )
                            }

                            if !displayedPeople.isEmpty {
                                peopleSection
                                    .padding(.top, displayedCards.isEmpty ? 0 : 12)
                            }

                            if let neighborHeading, !neighborCards.isEmpty {
                                Text(neighborHeading)
                                    .font(TVTheme.railTitleFont)
                                    .foregroundStyle(TVTheme.ink)
                                    .lineLimit(1)
                                    .padding(.top, 18)
                                    .padding(.bottom, 12)
                                    .accessibilityAddTraits(.isHeader)

                                TVPosterGrid(
                                    cards: neighborCards,
                                    columns: 5,
                                    posterSize: Self.searchPosterSize,
                                    columnSpacing: Self.searchColumnSpacing,
                                    rowSpacing: Self.searchRowSpacing,
                                    onSelect: { card in
                                        recordAndOpen(card)
                                    },
                                    onPlay: { card in
                                        recordAndPlay(card)
                                    },
                                    onOpenMenu: { card in
                                        withAnimation(reduceMotion ? nil : TVTheme.focus) {
                                            menuCard = card
                                        }
                                    },
                                    onFocusCard: { card in
                                        library.updateAmbientTint(for: card)
                                    }
                                )
                            }
                        }
                        .padding(.horizontal, Self.rightHorizontalBleed)
                        .padding(.bottom, 32)
                    }
                    .scrollClipDisabled()
                    .contentMargins(.top, 22, for: .scrollContent)
                    .contentMargins(.bottom, 48, for: .scrollContent)
                    .mask {
                        VStack(spacing: 0) {
                            LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                                .frame(height: 8)
                            Color.black
                        }
                    }
                    .onChange(of: router.scrollToTopToken) { _, _ in
                        withAnimation(reduceMotion ? nil : TVTheme.glide) {
                            scrollProxy.scrollTo("search-results-top", anchor: .top)
                        }
                    }
                }
            }
        }
        .padding(.top, Self.topContentOffset)
    }

    private var filterTabRow: some View {
        HStack(spacing: 8) {
            ForEach(visibleMediaFilters) { filter in
                let selected = mediaFilter == filter
                Button {
                    mediaFilter = filter
                } label: {
                    Text(filter.title)
                        .font(.polar(21, weight: .semibold, relativeTo: .headline))
                }
                .buttonStyle(TVPillButtonStyle(kind: .tab(selected: selected), height: 46))
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 6)
        .focusSection()
    }

    private var skeletonGrid: some View {
        let cols = Array(
            repeating: GridItem(.fixed(Self.searchPosterSize.width), spacing: Self.searchColumnSpacing, alignment: .top),
            count: 5
        )
        return LazyVGrid(columns: cols, alignment: .leading, spacing: Self.searchRowSpacing) {
            ForEach(0..<10, id: \.self) { index in
                PolarSkeleton(cornerRadius: 0, staggerIndex: index % 5 + index / 5)
                    .frame(
                        width: Self.searchPosterSize.width,
                        height: Self.searchPosterSize.height
                    )
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private var emptyResultsState: some View {
        let emptyQuery = trimmedQuery.isEmpty ? (activePivot?.anchorTitle ?? "") : trimmedQuery
        let title = emptyQuery.isEmpty
            ? L10n.Browse.noResults
            : L10n.Browse.noResultsFor(query: emptyQuery)
        let hint: String? = mediaFilter != .all
            ? PolarL10n.string(
                "apple_player.tvSearchSwitchToAll",
                defaultValue: "Try switching to All."
            )
            : nil

        return VStack(alignment: .leading, spacing: 10) {
            Text(title)
                .font(.polar(24, weight: .semibold, relativeTo: .title3))
                .foregroundStyle(TVTheme.ink)

            if let hint {
                Text(hint)
                    .font(.polar(20, weight: .regular, relativeTo: .callout))
                    .foregroundStyle(TVTheme.ink3)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.top, 16)
    }

    private var peopleSection: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(L10n.Browse.Search.people)
                .font(TVTheme.railTitleFont)
                .foregroundStyle(TVTheme.ink)
                .accessibilityAddTraits(.isHeader)

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 24) {
                    ForEach(displayedPeople, id: \.id) { person in
                        TVSearchPersonCircle(person: person) {
                            withAnimation(reduceMotion ? nil : TVTheme.panelIn) {
                                selectedPerson = SearchPersonTarget(person: person)
                            }
                        }
                    }
                }
                .padding(.leading, 4)
                .padding(.trailing, 20)
                .padding(.vertical, 20)
            }
            .scrollClipDisabled()
            .focusSection()
        }
        .padding(.bottom, 28)
    }

    // MARK: - Helpers & Options Menu

    private func applyQuery(_ value: String, recordRecent: Bool) {
        activePivot = nil
        excludedSignalIDs = []
        query = value
        if recordRecent {
            library.addRecentSearch(value)
        }
    }

    private func commitCurrentQuery() {
        if trimmedQuery.count >= 2 {
            library.addRecentSearch(trimmedQuery)
        }
    }

    private func recordAndOpen(_ card: Card) {
        if trimmedQuery.count >= 2 {
            library.addRecentSearch(trimmedQuery)
        }
        router.openDetail(library.resolvedCard(for: card), returnFocusID: "search:\(card.id)")
    }

    private func recordAndPlay(_ card: Card) {
        if trimmedQuery.count >= 2 {
            library.addRecentSearch(trimmedQuery)
        }
        router.playCard(card, library: library)
    }

    private func optionsActions(for card: Card) -> [TVMenuAction] {
        let resolved = library.resolvedCard(for: card)
        let isSaved = library.isSaved(resolved.id)
        return [
            TVMenuAction(
                id: "play",
                title: L10n.Detail.play,
                icon: "play.fill",
                action: { recordAndPlay(resolved) }
            ),
            TVMenuAction(
                id: "detail",
                title: PolarL10n.string("apple_player.tvMoreInfo", defaultValue: "More Info"),
                icon: "info.circle",
                action: { recordAndOpen(resolved) }
            ),
            TVMenuAction(
                id: "library",
                title: isSaved ? L10n.AppleBrowse.removeFromMyList : L10n.Detail.addToList,
                icon: isSaved ? "checkmark" : "plus",
                action: { library.toggleSaved(card: resolved) }
            ),
        ]
    }

    private func upgraded(_ hit: SmartHitFfi) -> Card {
        if let hydrated = hydratedById[hit.card.id] {
            return library.resolvedCard(for: hydrated)
        }
        if let live = liveResults?.movies.first(where: { $0.id == hit.card.id })
            ?? liveResults?.series.first(where: { $0.id == hit.card.id }) {
            return library.resolvedCard(for: live)
        }
        return library.resolvedCard(for: hit.card)
    }

    private func isAnimeHit(_ hit: SmartHitFfi) -> Bool {
        if hit.mediaType.lowercased() == "anime" { return true }
        return Self.isAnimeCard(hit.card)
    }

    private static func isAnimeCard(_ card: Card) -> Bool {
        let id = card.id.lowercased()
        return id.hasPrefix("anilist:") || id.hasPrefix("kitsu:") || id.hasPrefix("mal:")
    }

    private func matchesMediaFilter(kind: String, isAnime: Bool) -> Bool {
        if isAnime && !library.showAnimeTab { return false }
        switch mediaFilter {
        case .all:
            return true
        case .movies:
            return !isAnime && kind == "movie"
        case .shows:
            return !isAnime && kind != "movie"
        case .anime:
            return isAnime
        }
    }

    // MARK: - Debounced 250ms Smart Search v2 + Fallback Pipeline

    private func performSearch() async {
        searchGeneration += 1
        let generation = searchGeneration
        let trimmed = trimmedQuery
        guard hasQuery, let client = library.client else {
            smartOutput = nil
            liveResults = nil
            hydratedById = [:]
            loadingPhaseA = false
            loadingLive = false
            return
        }

        liveResults = nil
        loadingPhaseA = true
        loadingLive = false
        defer {
            if generation == searchGeneration {
                loadingPhaseA = false
                loadingLive = false
            }
        }

        if excludedSignalIDs.isEmpty && activePivot == nil {
            try? await Task.sleep(for: .milliseconds(250))
        }
        guard !Task.isCancelled, generation == searchGeneration else { return }

        let pivotReq = activePivot.map {
            SmartPivotInput(anchorId: $0.anchorId, anchorTitle: $0.anchorTitle, modifier: trimmed)
        }
        let profile = activeProfile
        let req = SmartSearchRequestFfi(
            query: trimmed,
            limit: 36,
            excludeSignals: excludedSignalIDs,
            allowAnime: library.showAnimeTab,
            certMax: profile?.viewingLimit,
            hideUnrated: profile?.hideUnrated ?? false,
            pivot: pivotReq
        )
        let out = await client.smartSearchV2(req: req)
        guard !Task.isCancelled, generation == searchGeneration else { return }

        smartOutput = out
        let needsLive = (out.shouldFetchLiveText || out.hits.isEmpty) && activePivot == nil && !trimmed.isEmpty
        if needsLive {
            loadingLive = true
        }
        loadingPhaseA = false

        if !needsLive {
            liveResults = nil
            let hydrateReq = Array((out.hits + out.neighbors.prefix(6)).prefix(24)).map { hit in
                HydrateItemFfi(
                    id: hit.card.id,
                    mediaType: hit.card.kind,
                    tmdbId: nil,
                    anilistId: nil
                )
            }
            if !hydrateReq.isEmpty {
                let upgradedCards = await client.hydrateSmartHits(ids: hydrateReq)
                if !Task.isCancelled, generation == searchGeneration {
                    var map = hydratedById
                    for c in upgradedCards { map[c.id] = c }
                    hydratedById = map
                }
            }
        } else {
            defer {
                if generation == searchGeneration {
                    loadingLive = false
                }
            }
            let fetched = try? await client.search(query: trimmed)
            guard !Task.isCancelled, generation == searchGeneration else { return }
            liveResults = fetched
        }
    }

    private func loadDiscoverSuggestionsIfNeeded() async {
        guard discoverSuggestions.isEmpty else { return }
        if let firstRow = library.rows.first, !firstRow.cards.isEmpty {
            discoverSuggestions = Array(firstRow.cards.prefix(25))
            return
        }
        guard let client = library.client else { return }
        async let trendingMovies: [Card] = (try? await client.catalog(kind: "movie", id: "trending", skip: 0, genre: nil)) ?? []
        async let trendingShows: [Card] = (try? await client.catalog(kind: "series", id: "trending", skip: 0, genre: nil)) ?? []
        let (m, s) = await (trendingMovies, trendingShows)
        guard !Task.isCancelled else { return }
        var interleaved: [Card] = []
        for idx in 0..<max(m.count, s.count) {
            if idx < m.count { interleaved.append(m[idx]) }
            if idx < s.count { interleaved.append(s[idx]) }
        }
        discoverSuggestions = Array(interleaved.prefix(25))
    }
}

// MARK: - Left-Column Borderless Text Rows

private struct TVSearchTextRow: View {
    let title: String
    let icon: String?
    let action: () -> Void

    @FocusState private var isFocused: Bool

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                if let icon {
                    Image(systemName: icon)
                        .font(.system(size: 18, weight: .semibold))
                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink2.opacity(0.60))
                        .frame(width: 22)
                }

                Text(title)
                    .font(.polar(21, weight: .medium, relativeTo: .callout))
                    .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink2)
                    .lineLimit(1)

                Spacer(minLength: 0)
            }
        }
        .buttonStyle(
            TVRowButtonStyle(
                cornerRadius: 12,
                horizontalPadding: 16,
                verticalPadding: 10,
                minHeight: 50
            )
        )
        .focused($isFocused)
    }
}

private struct TVSearchSmallActionButton: View {
    let title: String
    let action: () -> Void

    @FocusState private var isFocused: Bool

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(.polar(19, weight: .semibold, relativeTo: .caption))
                .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink3)
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
        }
        .buttonStyle(
            TVRowButtonStyle(
                cornerRadius: 12,
                horizontalPadding: 14,
                verticalPadding: 6,
                minHeight: 38
            )
        )
        .fixedSize(horizontal: true, vertical: false)
        .focused($isFocused)
    }
}

// MARK: - Circular People Strip & Filmography Panel

private struct TVSearchPersonCircle: View {
    let person: PersonResult
    let onSelect: () -> Void

    @FocusState private var isFocused: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var initials: String {
        let parts = person.name.split(separator: " ").prefix(2)
        return parts.compactMap { $0.first.map(String.init) }.joined().uppercased()
    }

    var body: some View {
        VStack(spacing: 14) {
            Button(action: onSelect) {
                TVArtworkImage(
                    url: person.photo,
                    label: initials,
                    maxPixelSize: 320,
                    contentMode: .fill,
                    placeholderIcon: "person.fill"
                )
                .frame(width: 124, height: 124)
                .clipShape(Circle())
            }
            .buttonStyle(TVArtworkButtonStyle(cornerRadius: 62, lift: 1.06, showRing: true))
            .focused($isFocused)
            .accessibilityLabel(person.name)

            Text(person.name)
                .font(.polar(19, weight: .semibold, relativeTo: .callout))
                .foregroundStyle(isFocused ? TVTheme.ink : TVTheme.ink2)
                .lineLimit(1)
                .frame(width: 144, alignment: .center)
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
        }
    }
}

private struct TVSearchPersonPanel: View {
    let person: PersonResult
    let onSelectCard: (Card) -> Void
    let onPlayCard: (Card) -> Void

    @EnvironmentObject private var library: Library

    @State private var info: PersonPageInfo?
    @State private var loading = true

    private var actingCards: [Card] {
        (info?.acting ?? []).prefix(25).map { library.resolvedCard(for: $0) }
    }

    private var directingCards: [Card] {
        (info?.directing ?? []).prefix(20).map { library.resolvedCard(for: $0) }
    }

    var body: some View {
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 0) {
                TVPanelHeader(
                    title: info?.name ?? person.name,
                    subtitle: info?.knownFor ?? person.knownFor
                )

                if let bio = info?.biography?.trimmingCharacters(in: .whitespacesAndNewlines),
                   !bio.isEmpty {
                    Text(bio)
                        .font(TVTheme.detailSynopsisFont)
                        .foregroundStyle(TVTheme.ink2)
                        .lineSpacing(8)
                        .lineLimit(4)
                        .frame(maxWidth: 1120, alignment: .leading)
                        .padding(.horizontal, TVTheme.inset)
                        .padding(.bottom, 36)
                }

                if loading {
                    HStack(spacing: 16) {
                        ProgressView()
                            .tint(TVTheme.ink)
                        Text(L10n.Common.loading)
                            .font(TVTheme.panelSubFont)
                            .foregroundStyle(TVTheme.ink2)
                    }
                    .padding(.horizontal, TVTheme.inset)
                    .padding(.vertical, 32)
                } else {
                    if !actingCards.isEmpty {
                        filmographySection(title: L10n.Detail.cast, cards: actingCards)
                    }

                    if !directingCards.isEmpty {
                        filmographySection(title: L10n.Detail.directors, cards: directingCards)
                    }

                    if actingCards.isEmpty && directingCards.isEmpty {
                        Text(L10n.Browse.noResults)
                            .font(.polar(24, weight: .semibold, relativeTo: .headline))
                            .foregroundStyle(TVTheme.ink3)
                            .padding(.horizontal, TVTheme.inset)
                            .padding(.vertical, 24)
                    }
                }
            }
            .padding(.bottom, 80)
        }
        .scrollClipDisabled()
        .task(id: person.id) {
            guard let client = library.client else {
                loading = false
                return
            }
            defer { loading = false }
            info = try? await client.person(tmdbId: person.id)
        }
    }

    private func filmographySection(title: String, cards: [Card]) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(title)
                .font(TVTheme.railTitleFont)
                .foregroundStyle(TVTheme.ink)
                .accessibilityAddTraits(.isHeader)

            TVPosterGrid(
                cards: cards,
                columns: 7,
                posterSize: CGSize(width: 214, height: 321),
                columnSpacing: 24,
                rowSpacing: 54,
                onSelect: onSelectCard,
                onPlay: onPlayCard
            )
        }
        .padding(.horizontal, TVTheme.inset)
        .padding(.bottom, 24)
    }
}
