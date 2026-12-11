import Foundation
import PolarKit
import SwiftUI

private struct ChosenSource: Identifiable {
    let id = UUID()
    let playing: Playing
    let source: Source
}

private struct SourceAddonGroup: Identifiable {
    let id: String
    let title: String
    let items: [ScoredSourceItem]
}

/// Standalone full-screen borderless source picker pushed when playback opens without a pinned source (§7.2).
/// Paints the title backdrop blurred at 25% opacity beneath `TVTheme.panelBase` so it matches the TitleView panel.
struct SourcesView: View {
    let playing: Playing

    @EnvironmentObject private var library: Library
    @State private var chosen: ChosenSource?

    private var headerSubtitle: String {
        if let episode = playing.episode {
            let seasonEp = "S\(episode.season) · E\(episode.episode)"
            if episode.title.isEmpty {
                return "\(playing.card.name) · \(seasonEp)"
            }
            return "\(playing.card.name) · \(seasonEp) · \(episode.title)"
        }
        if let releaseInfo = playing.card.releaseInfo, !releaseInfo.isEmpty {
            return "\(playing.card.name) · \(releaseInfo)"
        }
        return playing.card.name
    }

    private var backdropURL: String? {
        playing.episode?.thumbnail ?? playing.card.background ?? playing.card.poster
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            standaloneBackground

            VStack(alignment: .leading, spacing: 0) {
                TVPanelHeader(
                    title: L10n.Detail.chooseASource,
                    subtitle: headerSubtitle
                )

                TVSourceList(playing: playing) { source in
                    chosen = ChosenSource(playing: resolvedPlaying(), source: source)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .ignoresSafeArea()
        .toolbar(.hidden, for: .navigationBar)
        .onAppear {
            library.updateAmbientTint(for: playing.card, immediate: true)
        }
        .fullScreenCover(
            item: $chosen,
            onDismiss: {
                library.refreshProgress()
            }
        ) { picked in
            PlayerScreen(playing: picked.playing, source: picked.source)
        }
    }

    private var standaloneBackground: some View {
        ZStack {
            TVTheme.canvas

            if let backdropURL, !backdropURL.isEmpty {
                TVArtworkImage(
                    url: backdropURL,
                    fallbackURL: playing.card.poster,
                    label: "",
                    maxPixelSize: 1280,
                    contentMode: .fill,
                    alignment: .top
                )
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .opacity(0.25)
                .blur(radius: 30)
            }

            TVTheme.panelBase
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    /// Resolves the latest saved progress for this video so switching sources or re-opening
    /// playback never restarts from a stale `resumeAt`.
    private func resolvedPlaying() -> Playing {
        guard let client = library.client else { return playing }
        let latest = client.progressFor(metaId: playing.card.id)
            .first(where: { $0.videoId == playing.videoId })
        guard let latest else { return playing }
        return Playing(
            card: playing.card,
            videoId: playing.videoId,
            episode: playing.episode,
            resumeAt: resumeAt(latest)
        )
    }
}

// MARK: - Reusable Borderless Source List (Shared by TitleView Panel & Standalone SourcesView)

/// Borderless, chip-free cinema source list (§7.2):
/// - Full inner width (`1784pt` at `TVTheme.inset = 68`), grouped by user-installed add-on with `TVTheme.eyebrowFont` headers
/// - Fill-swap `TVRowButtonStyle` rows (`minHeight: 88`, radius `18`, zero scale, zero strokes)
/// - Line 1: plain ` · `-joined quality tokens (`2160p · HDR · Atmos`) + trailing file size
/// - Line 2: optional plain `Ready · ` text + middle-truncated filename/title + codec/language/episode notes
/// - 4 skeleton rows while loading; minimal text + `Try Again` pill on error or empty results.
struct TVSourceList: View {
    let playing: Playing
    var preloadedResponse: ScoredSourcesResponse? = nil
    let onPick: (Source) -> Void
    var onResponseLoaded: ((ScoredSourcesResponse) -> Void)? = nil

    @EnvironmentObject private var library: Library
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var response: ScoredSourcesResponse?
    @State private var loading = true
    @State private var filter = SourceFilterState()
    @State private var loadGeneration = 0
    @State private var readinessByURL: [String: StreamReadiness] = [:]
    @State private var readinessTask: Task<Void, Never>?
    @State private var progressEntries: [Resume] = []
    @State private var rememberedRowID: String?

    @FocusState private var focusedRowID: String?
    @FocusState private var skeletonFocused: Bool
    @FocusState private var emptyActionFocused: Bool
    @Namespace private var listScope
    @Namespace private var emptyScope

    private var allSources: [ScoredSourceItem] {
        response?.sources ?? []
    }

    private var facets: SourceFacets {
        SourceFacets(items: allSources, filter: filter)
    }

    private var filteredSources: [ScoredSourceItem] {
        filter.apply(to: allSources)
    }

    private var matchingSources: [ScoredSourceItem] {
        filteredSources.filter { !$0.source.otherEpisode }
    }

    private var otherEpisodeSources: [ScoredSourceItem] {
        filteredSources.filter { $0.source.otherEpisode }
    }

    private var isAnime: Bool {
        let id = playing.card.id.lowercased()
        return id.hasPrefix("anilist:") || id.hasPrefix("kitsu:") || id.hasPrefix("mal:")
    }

    private var showFilterTabs: Bool {
        guard !allSources.isEmpty else { return false }
        return facets.resolutions.count > 1 || facets.addons.count > 1 || filter.isActive
    }

    private var resolvedLastUsed: LastUsedMatch? {
        LastUsedResolver.resolve(
            progress: progressEntries,
            metaId: playing.card.id,
            videoId: playing.videoId,
            items: matchingSources,
            isSeries: playing.card.kind == "series"
        )
    }

    private var progressSyncToken: String {
        let latestUpdated = library.continueWatching
            .first(where: { $0.metaId == playing.card.id })?
            .updatedAt ?? 0
        return "\(playing.card.id)|\(playing.videoId)|\(latestUpdated)|\(library.continueWatching.count)"
    }

    /// Groups matching sources by add-on name (preserving first-seen rank order) without ever hardcoding names.
    /// On Best Match sort, lifts the last-used source to index 0 of its own add-on group when playable.
    private var addonGroups: [SourceAddonGroup] {
        var order: [String] = []
        var grouped: [String: [ScoredSourceItem]] = [:]
        for item in matchingSources {
            let name = item.source.addon.trimmingCharacters(in: .whitespacesAndNewlines)
            let key = name.isEmpty ? L10n.Player.sources : name
            if grouped[key] == nil {
                order.append(key)
            }
            grouped[key, default: []].append(item)
        }
        let liftKey = filter.sort == .best ? resolvedLastUsed?.key : nil
        return order.enumerated().compactMap { index, addon in
            guard let items = grouped[addon], !items.isEmpty else { return nil }
            let ordered = LastUsedResolver.liftingFirst(items, matchingKey: liftKey) { item in
                readinessByURL[item.source.url] != .notReady
            }
            return SourceAddonGroup(id: "addon:\(index):\(addon)", title: addon, items: ordered)
        }
    }

    private func markedLastUsedRowID(in groups: [SourceAddonGroup], lastUsedKey: String?) -> String? {
        guard let lastUsedKey else { return nil }
        for group in groups {
            for (index, item) in group.items.enumerated() {
                if SourceIdentity.key(for: item.source) == lastUsedKey {
                    return Self.rowID(groupID: group.id, index: index)
                }
            }
        }
        return nil
    }

    private var firstRowID: String? {
        if let firstGroup = addonGroups.first, firstGroup.items.first != nil {
            return Self.rowID(groupID: firstGroup.id, index: 0)
        }
        if otherEpisodeSources.first != nil {
            return Self.rowID(groupID: "other", index: 0)
        }
        return nil
    }

    var body: some View {
        Group {
            if loading && response == nil {
                skeletonRowsView
            } else if let response {
                if response.sources.isEmpty {
                    plainEmptyState(
                        title: L10n.AppleDetail.noSourcesFoundTitle,
                        hint: emptyReason(response),
                        actionTitle: PolarL10n.string("apple_player.tryAgain", defaultValue: "Try Again"),
                        action: {
                            Task { await load(force: true) }
                        }
                    )
                } else {
                    loadedListContent(response)
                }
            } else {
                plainEmptyState(
                    title: L10n.AppleDetail.noSourcesFoundTitle,
                    hint: nil,
                    actionTitle: PolarL10n.string("apple_player.tryAgain", defaultValue: "Try Again"),
                    action: {
                        Task { await load(force: true) }
                    }
                )
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .task(id: playing.videoId) {
            await load(force: false)
        }
        .task(id: progressSyncToken) {
            await loadProgressEntries()
        }
        .onChange(of: loading) { wasLoading, isLoading in
            guard wasLoading, !isLoading else { return }
            restoreFocusForCurrentState()
        }
        .onChange(of: filteredSources.isEmpty) { _, isEmpty in
            guard !loading else { return }
            if isEmpty {
                claimEmptyActionFocus()
            } else {
                claimListRowFocus()
            }
        }
        .onDisappear {
            readinessTask?.cancel()
            readinessTask = nil
        }
    }

    private func restoreFocusForCurrentState() {
        if response == nil || allSources.isEmpty || filteredSources.isEmpty {
            claimEmptyActionFocus()
        } else {
            claimListRowFocus()
        }
    }

    private func claimEmptyActionFocus() {
        emptyActionFocused = true
        Task { @MainActor in
            await Task.yield()
            guard !loading || response != nil else { return }
            if !emptyActionFocused {
                emptyActionFocused = true
            }
            try? await Task.sleep(for: .milliseconds(80))
            guard !Task.isCancelled else { return }
            if !emptyActionFocused && (response == nil || allSources.isEmpty || filteredSources.isEmpty) {
                emptyActionFocused = true
            }
        }
    }

    private func claimListRowFocus() {
        guard let initial = rememberedRowID ?? firstRowID else { return }
        focusedRowID = initial
        Task { @MainActor in
            await Task.yield()
            if focusedRowID == nil {
                focusedRowID = initial
            }
            try? await Task.sleep(for: .milliseconds(80))
            guard !Task.isCancelled else { return }
            if focusedRowID == nil && !filteredSources.isEmpty {
                focusedRowID = rememberedRowID ?? firstRowID
            }
        }
    }

    // MARK: - Loading Skeleton (4 Borderless Rows)

    private var skeletonRowsView: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(0..<4, id: \.self) { index in
                PolarSkeleton(cornerRadius: 0, staggerIndex: index)
                    .frame(maxWidth: .infinity, minHeight: 88, maxHeight: 88)
            }
        }
        .padding(.horizontal, TVTheme.inset)
        .padding(.top, 18)
        .focusable()
        .focused($skeletonFocused)
        .focusEffectDisabled()
        .onAppear {
            skeletonFocused = true
            Task { @MainActor in
                await Task.yield()
                if loading && response == nil && !skeletonFocused {
                    skeletonFocused = true
                }
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            PolarL10n.string("apple_player.tvLookingForSources", defaultValue: "Looking for sources…")
        )
    }

    // MARK: - Plain Text Empty / Error State

    private func plainEmptyState(
        title: String,
        hint: String?,
        actionTitle: String,
        action: @escaping () -> Void
    ) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title)
                .font(.polar(24, weight: .semibold, relativeTo: .title3))
                .foregroundStyle(TVTheme.ink)

            if let hint, !hint.isEmpty {
                Text(hint)
                    .font(.polar(20, weight: .regular, relativeTo: .callout))
                    .foregroundStyle(TVTheme.ink3)
                    .frame(maxWidth: 960, alignment: .leading)
            }

            Button(actionTitle, action: action)
                .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 220, height: 54, anchor: .leading))
                .focused($emptyActionFocused)
                .prefersDefaultFocus(true, in: emptyScope)
                .padding(.top, 10)
        }
        .padding(.horizontal, TVTheme.inset)
        .padding(.top, 18)
        .focusSection()
        .focusScope(emptyScope)
        .defaultFocus($emptyActionFocused, true)
        .onAppear {
            claimEmptyActionFocus()
        }
        .task(id: "\(title)|\(actionTitle)") {
            claimEmptyActionFocus()
        }
    }

    // MARK: - Loaded Sources Scroll List

    private func loadedListContent(_ response: ScoredSourcesResponse) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            if showFilterTabs {
                filterTabsRow
            }

            if !response.failed.isEmpty {
                Text(
                    PolarL10n.format(
                        "apple_player.tvAddonsDidntAnswer",
                        defaultValue: "Didn't answer: %1$@",
                        response.failed.joined(separator: ", ")
                    )
                )
                .font(.polar(19, weight: .regular, relativeTo: .callout))
                .foregroundStyle(TVTheme.ink3)
                .lineLimit(1)
                .padding(.horizontal, TVTheme.inset)
            }

            if filteredSources.isEmpty {
                plainEmptyState(
                    title: PolarL10n.string(
                        "apple_player.tvNoMatchingSources",
                        defaultValue: "No matching sources"
                    ),
                    hint: nil,
                    actionTitle: PolarL10n.string("apple_player.tvResetFilters", defaultValue: "Reset Filters"),
                    action: {
                        filter = SourceFilterState()
                    }
                )
            } else {
                let groups = addonGroups
                let lastUsed = resolvedLastUsed
                let markedRowID = markedLastUsedRowID(in: groups, lastUsedKey: lastUsed?.key)
                ScrollViewReader { proxy in
                    ScrollView(.vertical, showsIndicators: false) {
                        LazyVStack(alignment: .leading, spacing: 24) {
                            ForEach(groups) { group in
                                sourceGroupSection(
                                    groupID: group.id,
                                    heading: group.title,
                                    items: group.items,
                                    lastUsed: lastUsed,
                                    markedRowID: markedRowID
                                )
                            }

                            if !otherEpisodeSources.isEmpty {
                                sourceGroupSection(
                                    groupID: "other",
                                    heading: PolarL10n.string(
                                        "apple_player.tvOtherEpisodes",
                                        defaultValue: "Other Episodes"
                                    ),
                                    items: otherEpisodeSources,
                                    lastUsed: nil,
                                    markedRowID: nil
                                )
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, TVTheme.inset)
                        .padding(.top, 18)
                        .padding(.bottom, 84)
                    }
                    .scrollClipDisabled()
                    .focusSection()
                    .focusScope(listScope)
                    .defaultFocus($focusedRowID, rememberedRowID ?? firstRowID)
                    .onChange(of: focusedRowID) { _, newValue in
                        guard let newValue else { return }
                        rememberedRowID = newValue
                        if reduceMotion {
                            proxy.scrollTo(newValue, anchor: .center)
                        } else {
                            withAnimation(TVTheme.glide) {
                                proxy.scrollTo(newValue, anchor: .center)
                            }
                        }
                    }
                    .onAppear {
                        let initial = rememberedRowID ?? firstRowID
                        if focusedRowID == nil {
                            claimListRowFocus()
                        }
                        if let initial {
                            proxy.scrollTo(initial, anchor: .center)
                        }
                    }
                }
            }
        }
    }

    private var filterTabsRow: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                if facets.resolutions.count > 1 {
                    Button(SourceFilterState.ResolutionFilter.all.localizedLabel) {
                        filter.resolution = .all
                    }
                    .buttonStyle(
                        TVPillButtonStyle(
                            kind: .tab(selected: filter.resolution == .all),
                            height: 46
                        )
                    )

                    ForEach(facets.resolutions) { option in
                        if let resolution = SourceFilterState.ResolutionFilter(rawValue: option.key) {
                            let isSelected = filter.resolution == resolution
                            Button(option.label) {
                                filter.resolution = isSelected ? .all : resolution
                            }
                            .buttonStyle(
                                TVPillButtonStyle(
                                    kind: .tab(selected: isSelected),
                                    height: 46
                                )
                            )
                        }
                    }
                }

                Button(filter.sort.localizedLabel) {
                    cycleSort()
                }
                .buttonStyle(
                    TVPillButtonStyle(
                        kind: .tab(selected: filter.sort != .best),
                        height: 46
                    )
                )

                if filter.isActive {
                    Button(L10n.Common.clear) {
                        filter = SourceFilterState()
                    }
                    .buttonStyle(TVPillButtonStyle(kind: .tab(selected: false), height: 46))
                }
            }
            .padding(.horizontal, TVTheme.inset)
            .padding(.vertical, 14)
        }
        .scrollClipDisabled()
        .focusSection()
    }

    private func sourceGroupSection(
        groupID: String,
        heading: String,
        items: [ScoredSourceItem],
        lastUsed: LastUsedMatch?,
        markedRowID: String?
    ) -> some View {
        let preferredTarget = rememberedRowID ?? firstRowID
        return VStack(alignment: .leading, spacing: 8) {
            Text(heading.uppercased())
                .font(TVTheme.eyebrowFont)
                .tracking(PolarL10n.isArabicScriptActive ? 0 : 1.2)
                .foregroundStyle(TVTheme.ink3)
                .lineLimit(1)
                .padding(.leading, 24)
                .accessibilityAddTraits(.isHeader)

            VStack(alignment: .leading, spacing: 6) {
                ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                    let rowID = Self.rowID(groupID: groupID, index: index)
                    TVSourceRow(
                        item: item,
                        lastUsed: rowID == markedRowID ? lastUsed : nil,
                        currentVideoId: playing.videoId,
                        readiness: readinessByURL[item.source.url],
                        isFocused: focusedRowID == rowID,
                        onSelect: { onPick(item.source) }
                    )
                    .focused($focusedRowID, equals: rowID)
                    .prefersDefaultFocus(rowID == preferredTarget, in: listScope)
                    .id(rowID)
                }
            }
        }
    }

    private static func rowID(groupID: String, index: Int) -> String {
        "\(groupID)#\(index)"
    }

    // MARK: - Loading & Readiness Probing

    private func cycleSort() {
        let all = SourceFilterState.Sort.allCases
        if let idx = all.firstIndex(of: filter.sort) {
            filter.sort = all[(idx + 1) % all.count]
        } else {
            filter.sort = .best
        }
    }

    private func emptyReason(_ response: ScoredSourcesResponse) -> String? {
        guard !response.asked.isEmpty else { return nil }
        return PolarL10n.format(
            "apple_player.tvNoSourcesCheckedShort",
            defaultValue: "Checked %1$@.",
            response.asked.joined(separator: ", ")
        )
    }

    private func loadProgressEntries() async {
        guard let client = library.client else {
            progressEntries = []
            return
        }
        let metaId = playing.card.id
        let entries = await Task.detached(priority: .userInitiated) {
            client.progressFor(metaId: metaId)
        }.value
        guard !Task.isCancelled else { return }
        progressEntries = entries
    }

    private func load(force: Bool) async {
        if !force, response == nil, let preloaded = preloadedResponse {
            applyLoadedResponse(preloaded)
            loading = false
            return
        }

        guard let client = library.client else {
            loading = false
            return
        }
        if !force, response != nil {
            loading = false
            return
        }

        loadGeneration += 1
        let generation = loadGeneration
        loading = true
        defer {
            if generation == loadGeneration {
                loading = false
            }
        }

        let fetched = await client.sources(
            kind: playing.card.kind,
            videoId: playing.videoId,
            device: library.deviceCapabilities(),
            runtimeSec: nil,
            connectionMbps: nil
        )
        guard !Task.isCancelled, generation == loadGeneration else { return }
        applyLoadedResponse(fetched)
        onResponseLoaded?(fetched)
    }

    private func applyLoadedResponse(_ fetched: ScoredSourcesResponse) {
        response = fetched
        filter = SourceFilterState.defaultFilter(
            for: fetched.sources,
            settings: library.settings,
            isAnime: isAnime
        )
        startReadinessProbes(for: fetched.sources)
    }

    private func startReadinessProbes(for items: [ScoredSourceItem]) {
        readinessTask?.cancel()
        readinessTask = nil
        guard let client = library.client else { return }

        let candidates = items
            .filter { !$0.source.otherEpisode && !$0.source.url.isEmpty }
            .prefix(12)
        guard !candidates.isEmpty else { return }

        let generation = loadGeneration
        let probeInputs: [(String, [Header])] = candidates.map { ($0.source.url, $0.source.headers) }
        readinessTask = Task {
            await withTaskGroup(of: (String, StreamReadiness).self) { group in
                for (url, headers) in probeInputs {
                    group.addTask {
                        let status = await client.streamReady(url: url, headers: headers)
                        return (url, status)
                    }
                }
                for await (url, status) in group {
                    guard !Task.isCancelled else { break }
                    await MainActor.run {
                        guard generation == loadGeneration else { return }
                        readinessByURL[url] = status
                    }
                }
            }
        }
    }
}

// MARK: - Single Borderless Source Row (§7.2)

private struct TVSourceRow: View {
    let item: ScoredSourceItem
    let lastUsed: LastUsedMatch?
    let currentVideoId: String
    let readiness: StreamReadiness?
    let isFocused: Bool
    let onSelect: () -> Void

    private var source: Source { item.source }
    private var quality: SourceQualityInfo { item.quality }

    private var lastUsedLabel: String? {
        lastUsed?.detailLabel(currentVideoId: currentVideoId, forTV: true)
    }

    /// Line 1 quality tokens joined with ` · ` (e.g. `2160p · HDR · Atmos`, `1080p · 5.1`).
    private var headlineTokens: String {
        let tags = Set(SourceFilterState.tagsOf(quality))
        var tokens: [String] = []

        if let resolution = quality.resolution, resolution > 0 {
            tokens.append("\(resolution)p")
        } else {
            tokens.append("SD")
        }

        if tags.contains("dv") {
            tokens.append("Dolby Vision")
        }
        if tags.contains("hdr10+") {
            tokens.append("HDR10+")
        } else if !tags.contains("dv") && tags.contains("hdr") {
            tokens.append("HDR")
        }

        if tags.contains("atmos") {
            tokens.append("Atmos")
        }
        if tags.contains("truehd") {
            tokens.append("TrueHD")
        }
        if tags.contains("dts:x") {
            tokens.append("DTS:X")
        } else if tags.contains("dts-hd") {
            tokens.append("DTS-HD")
        }
        if tags.contains("7.1") {
            tokens.append("7.1")
        } else if tags.contains("5.1") {
            tokens.append("5.1")
        }

        if tags.contains("remux") {
            tokens.append("Remux")
        }
        if quality.lowQualitySource {
            tokens.append("CAM")
        }

        if !tokens.isEmpty {
            return tokens.joined(separator: " · ")
        }
        let fallback = source.label.trimmingCharacters(in: .whitespacesAndNewlines)
        return fallback.isEmpty ? source.addon : fallback
    }

    private var formattedSize: String? {
        guard let bytes = quality.sizeBytes, bytes > 0 else { return nil }
        let gb = Double(bytes) / 1_000_000_000.0
        if gb >= 1.0 {
            return String(format: "%.1f GB", gb)
        }
        let mb = Double(bytes) / 1_000_000.0
        return String(format: "%.0f MB", mb)
    }

    private var filenameLine: String {
        let raw = source.text.trimmingCharacters(in: .whitespacesAndNewlines)
        let base = raw.isEmpty
            ? source.label.trimmingCharacters(in: .whitespacesAndNewlines)
            : raw
        let normalized = base
            .components(separatedBy: .newlines)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
            .joined(separator: " · ")
        return normalized.isEmpty ? source.addon : normalized
    }

    private var secondaryNotes: String {
        let tags = Set(SourceFilterState.tagsOf(quality))
        var parts: [String] = []

        if tags.contains("av2") {
            parts.append("AV2")
        } else if tags.contains("av1") {
            parts.append("AV1")
        } else if tags.contains("hevc") {
            parts.append("HEVC")
        } else if tags.contains("h.264") {
            parts.append("H.264")
        } else if let codec = quality.codec?.trimmingCharacters(in: .whitespacesAndNewlines), !codec.isEmpty {
            parts.append(codec.uppercased())
        }

        if tags.contains("10-bit") {
            parts.append("10-bit")
        }

        if let origin = quality.source?.trimmingCharacters(in: .whitespacesAndNewlines), !origin.isEmpty {
            parts.append(origin)
        }

        let langs = quality.languages.filter { !$0.isEmpty }
        if !langs.isEmpty {
            if langs.contains("multi") {
                parts.append(SourceFilterState.languageLabel("multi"))
            } else {
                let nonEnglish = langs.filter { $0.lowercased() != "en" }
                let shown = nonEnglish.isEmpty ? langs.prefix(1) : nonEnglish.prefix(2)
                let joined = shown.map { SourceFilterState.languageLabel($0) }.joined(separator: ", ")
                if !joined.isEmpty {
                    parts.append(joined)
                }
            }
        }

        if source.otherEpisode {
            parts.append(
                PolarL10n.string(
                    "apple_player.tvOtherEpisodeShort",
                    defaultValue: "Other episode"
                )
            )
        }

        let lowerFilename = filenameLine.lowercased()
        let filtered = parts.filter { part in
            !lowerFilename.contains(part.lowercased())
        }
        return filtered.joined(separator: " · ")
    }

    private var isReady: Bool {
        readiness == .ready
    }

    private var readyPrefix: String {
        PolarL10n.string("apple_player.tvSourceReady", defaultValue: "Ready")
    }

    private var accessibilityText: String {
        var components: [String] = [headlineTokens]
        if let lastUsedLabel {
            components.append(lastUsedLabel)
        }
        if let size = formattedSize {
            components.append(size)
        }
        if isReady {
            components.append(readyPrefix)
        }
        components.append(filenameLine)
        return components.joined(separator: ", ")
    }

    var body: some View {
        let lastUsedText = self.lastUsedLabel
        let lastUsedColor = PolarColors.lastUsedAccent(lightBackground: isFocused)
        Button(action: onSelect) {
            VStack(alignment: .leading, spacing: 5) {
                if let lastUsedText {
                    Text(lastUsedText.uppercased())
                        .font(.polar(14, weight: .bold, relativeTo: .caption2))
                        .tracking(PolarL10n.isArabicScriptActive ? 0 : 1.0)
                        .foregroundStyle(lastUsedColor)
                        .lineLimit(1)
                }

                HStack(alignment: .firstTextBaseline, spacing: 16) {
                    Text(headlineTokens)
                        .font(.polar(23, weight: .semibold, relativeTo: .headline))
                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                        .lineLimit(1)
                        .overlay(alignment: .leading) {
                            if lastUsedText != nil {
                                PolarLastUsedGlyph(size: 16)
                                    .foregroundStyle(lastUsedColor)
                                    .alignmentGuide(.leading) { $0[.trailing] + 6 }
                            }
                        }

                    Spacer(minLength: 16)

                    if let size = formattedSize {
                        Text(size)
                            .font(.polar(23, weight: .semibold, relativeTo: .headline).monospacedDigit())
                            .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                }

                HStack(spacing: 0) {
                    if isReady {
                        Text("\(readyPrefix) · ")
                            .fixedSize(horizontal: true, vertical: false)
                    }

                    Text(filenameLine)
                        .lineLimit(1)
                        .truncationMode(.middle)

                    if !secondaryNotes.isEmpty {
                        Text(" · \(secondaryNotes)")
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                }
                .font(TVTheme.rowSubFont)
                .foregroundStyle(isFocused ? TVTheme.focusInk.opacity(0.60) : TVTheme.ink3)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(
            TVRowButtonStyle(
                cornerRadius: 18,
                horizontalPadding: 24,
                verticalPadding: 14,
                minHeight: 88,
                unfocusedFill: .clear,
                focusedFill: TVTheme.focusFill,
                focusedInk: TVTheme.focusInk,
                scaleOnFocus: 1.0
            )
        )
        .onPlayPauseCommand(perform: onSelect)
        .accessibilityLabel(accessibilityText)
    }
}
