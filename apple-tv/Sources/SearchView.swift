import PolarKit
import SwiftUI

/// Home's link to the tvOS Smart Search v2 screen.
struct SearchPage: Hashable {}

/// Native Apple TV Smart Search v2 routed through `PolarClient`:
/// - Remote/Siri-friendly `.searchable` + one-tap Vibe Prompts & Quick Constraint pills.
/// - Independent Phase A (`client.smartSearchV2`, instant local results) + Phase B
///   (`client.hydrateSmartHits` strictly in-place for semantic/filter/pivot queries, or `client.search`
///   when `shouldFetchLiveText` is true).
struct SearchView: View {
    @EnvironmentObject private var library: Library
    @EnvironmentObject private var account: Account

    @State private var query = ""
    @State private var smartOutput: SmartSearchOutputFfi?
    @State private var liveResults: SearchResponse?
    @State private var hydratedById: [String: Card] = [:]
    @State private var excludedSignalIDs: [String] = []
    @State private var activePivot: SmartPivotInput?
    @State private var loadingPhaseA = false
    @State private var loadingLive = false
    @State private var searchGeneration = 0

    private static let vibePrompts: [String] = [
        "comforting christmas movie",
        "cozy anime without fighting",
        "slow burn korean revenge thriller",
        "like inception but funnier",
        "a24 slow burn horror",
        "fun sci-fi movie not depressing",
    ]

    private static let quickModifiers: [(label: String, token: String)] = [
        ("Cozy", "cozy"),
        ("90s", "90s"),
        ("Under 100m", "under 100m"),
        ("Not scary", "not scary"),
        ("Top rated", "top rated"),
        ("Anime", "anime"),
        ("Movies", "movies"),
    ]

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var hasQuery: Bool {
        activePivot != nil || trimmedQuery.count >= 2
    }

    private var isSemanticMode: Bool {
        if activePivot != nil { return true }
        guard let kind = smartOutput?.intentKind else { return false }
        return kind == "semanticVibe" || kind == "filterBrowse" || kind == "pivotLike"
    }

    private var displayHits: [SmartHitFfi] {
        smartOutput?.hits ?? []
    }

    private var liveExtraCards: [Card] {
        guard let out = smartOutput, out.shouldFetchLiveText, let live = liveResults else { return [] }
        let existing = Set(displayHits.map(\.card.id))
        return (live.series + live.movies).filter { !existing.contains($0.id) }
    }

    private func upgraded(_ hit: SmartHitFfi) -> Card {
        if let h = hydratedById[hit.card.id] { return h }
        if let l = liveResults?.movies.first(where: { $0.id == hit.card.id })
            ?? liveResults?.series.first(where: { $0.id == hit.card.id }) {
            return l
        }
        return hit.card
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
        return "\(trimmedQuery)|\(excludedSignalIDs.joined(separator: ","))|\(activePivot?.anchorId ?? "")|\(profile?.id ?? ""):\(limitPart):\(unratedPart)"
    }

    var body: some View {
        ScrollView(.vertical) {
            LazyVStack(alignment: .leading, spacing: 40) {
                quickModifierRow

                if !hasQuery {
                    vibePromptsRow
                } else {
                    resultsContent
                }
            }
            .padding(.vertical, 24)
        }
        .navigationTitle("Search")
        .searchable(
            text: $query,
            prompt: activePivot?.anchorTitle.map { "Refine like \($0)…" } ?? "Titles, vibes, or describe a plot"
        )
        .onChange(of: trimmedQuery) { oldVal, newVal in
            if oldVal != newVal { excludedSignalIDs = [] }
        }
        .task(id: searchTaskId) {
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
                try? await Task.sleep(for: .milliseconds(75))
            }
            guard !Task.isCancelled, generation == searchGeneration else { return }

            let pivotReq = activePivot.map {
                SmartPivotInput(anchorId: $0.anchorId, anchorTitle: $0.anchorTitle, modifier: trimmed)
            }
            let profile = activeProfile
            let req = SmartSearchRequestFfi(
                query: trimmed,
                limit: 30,
                excludeSignals: excludedSignalIDs,
                allowAnime: true,
                certMax: profile?.viewingLimit,
                hideUnrated: profile?.hideUnrated ?? false,
                pivot: pivotReq
            )
            let out = await client.smartSearchV2(req: req)
            guard !Task.isCancelled, generation == searchGeneration else { return }

            smartOutput = out
            let needsLive = out.shouldFetchLiveText && activePivot == nil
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
                    let upgraded = await client.hydrateSmartHits(ids: hydrateReq)
                    if !Task.isCancelled, generation == searchGeneration {
                        var map = hydratedById
                        for c in upgraded { map[c.id] = c }
                        hydratedById = map
                    }
                }
            } else {
                defer {
                    if generation == searchGeneration {
                        loadingLive = false
                    }
                }
                try? await Task.sleep(for: .milliseconds(160))
                guard !Task.isCancelled, generation == searchGeneration else { return }
                let fetched = try? await client.search(query: trimmed)
                guard !Task.isCancelled, generation == searchGeneration else { return }
                liveResults = fetched
            }
        }
    }

    private var quickModifierRow: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 18) {
                ForEach(Self.quickModifiers, id: \.token) { mod in
                    Button("+ \(mod.label)") {
                        let base = trimmedQuery
                        if !base.localizedCaseInsensitiveContains(mod.token) {
                            query = base.isEmpty ? mod.token : "\(base) \(mod.token)"
                        }
                    }
                }
            }
            .padding(.vertical, 8)
        }
        .focusSection()
    }

    private var vibePromptsRow: some View {
        TvShelf(title: "Try Searching by Vibe") {
            ForEach(Self.vibePrompts, id: \.self) { prompt in
                Button {
                    activePivot = nil
                    query = prompt
                } label: {
                    Text(prompt)
                        .font(.callout.weight(.semibold))
                        .multilineTextAlignment(.leading)
                        .frame(width: 340, height: 110, alignment: .leading)
                        .padding(.horizontal, 24)
                }
            }
        }
    }

    @ViewBuilder
    private var resultsContent: some View {
        if let corrected = smartOutput?.correctedTitle, !corrected.isEmpty {
            HStack(spacing: 16) {
                Text("Showing results for")
                    .foregroundStyle(.secondary)
                Button(corrected) {
                    activePivot = nil
                    query = corrected
                }
            }
            .focusSection()
        }

        let signals = smartOutput?.signals ?? []
        if !signals.isEmpty || activePivot != nil {
            ScrollView(.horizontal) {
                HStack(spacing: 16) {
                    if let pivot = activePivot, !signals.contains(where: { $0.kind == "pivot" }) {
                        Button("Like: \(pivot.anchorTitle ?? "Title") ×") {
                            activePivot = nil
                        }
                    }
                    ForEach(signals, id: \.id) { sig in
                        Button(sig.removable ? "\(sig.label) ×" : sig.label) {
                            guard sig.removable else { return }
                            if sig.id.hasPrefix("pivot:"), activePivot != nil {
                                activePivot = nil
                            } else if !excludedSignalIDs.contains(sig.id) {
                                excludedSignalIDs.append(sig.id)
                            }
                        }
                        .disabled(!sig.removable)
                    }
                }
                .padding(.vertical, 8)
            }
            .focusSection()
        }

        if (loadingPhaseA || loadingLive) && displayHits.isEmpty && liveExtraCards.isEmpty {
            ProgressView().frame(maxWidth: .infinity)
        } else if displayHits.isEmpty && liveExtraCards.isEmpty {
            VStack(spacing: 24) {
                Notice(
                    title: "Nothing found for “\(trimmedQuery.isEmpty ? (activePivot?.anchorTitle ?? "") : trimmedQuery)”",
                    message: "Try removing a filter pill above or picking a vibe prompt."
                )
                let relaxations = smartOutput?.relaxations ?? []
                if !relaxations.isEmpty {
                    HStack(spacing: 20) {
                        ForEach(relaxations, id: \.dropSignalId) { rel in
                            Button(rel.label) {
                                if !excludedSignalIDs.contains(rel.dropSignalId) {
                                    excludedSignalIDs.append(rel.dropSignalId)
                                }
                            }
                        }
                    }
                    .focusSection()
                }
            }
        } else {
            if !displayHits.isEmpty {
                let heading = activePivot?.anchorTitle.map { "Similar to \($0)" } ?? "Top Results"
                TvShelf(title: heading) {
                    ForEach(displayHits, id: \.card.id) { hit in
                        let card = upgraded(hit)
                        NavigationLink(value: card) {
                            TvSmartCard(card: card, hit: isSemanticMode ? hit : nil)
                        }
                        .buttonStyle(.borderless)
                    }
                }
            }

            if !liveExtraCards.isEmpty {
                TvShelf(title: "More Matches") {
                    ForEach(liveExtraCards, id: \.id) { card in
                        NavigationLink(value: card) {
                            TvPosterCard(card: card)
                        }
                        .buttonStyle(.borderless)
                    }
                }
            }

            let neighbors = smartOutput?.neighbors ?? []
            if !neighbors.isEmpty,
               let anchorTitle = smartOutput?.anchorTitle ?? smartOutput?.correctedTitle {
                TvShelf(title: "More Like \(anchorTitle)") {
                    ForEach(neighbors, id: \.card.id) { hit in
                        let card = upgraded(hit)
                        NavigationLink(value: card) {
                            TvSmartCard(card: card, hit: hit)
                        }
                        .buttonStyle(.borderless)
                    }
                }
            }
        }
    }
}

private struct TvSmartCard: View {
    let card: Card
    let hit: SmartHitFfi?

    private var reasonLine: String? {
        guard let hit else { return nil }
        let tags = Array((hit.matchReasons + hit.whyTags).prefix(2))
        return tags.isEmpty ? nil : tags.joined(separator: " · ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            TvArtwork(url: card.poster, label: card.name)
                .frame(width: 240, height: 360)
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            Text(card.name)
                .font(.caption.weight(.semibold))
                .lineLimit(1)
                .frame(width: 240, alignment: .leading)
            if let reasonLine {
                Text(reasonLine)
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .frame(width: 240, alignment: .leading)
            }
        }
    }
}
