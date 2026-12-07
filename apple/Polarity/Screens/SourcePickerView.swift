import PolarKit
import SwiftUI
import UIKit

/// Backwards-compatible alias keeping callers working while presenting Polarity's
/// full-screen blurred-glass `SourcesOverlayView`.
typealias SourcePickerView = SourcesOverlayView

/// Polarity's signature blurred-glass cardless Sources overlay (`src/phone/SourcesOverlay.tsx`):
/// translucent pill filter chips at top, full-width cardless 3-column source rows cleanly aligned
/// underneath with crisp outlined micro-badges, stream readiness checks, source inspection sheet,
/// and a floating 58pt round close button at foot. Adapts cleanly to both Light and Dark mode.
struct SourcesOverlayView: View {
    enum OverlaySubView {
        case list
        case addon
        case filters
    }

    let request: SourceSheetRequest
    @Bindable var model: AppModel
    var currentSourceURL: String? = nil
    /// When `true`, tapping a source starts an offline download instead of opening the player.
    var downloadOnly: Bool = false
    var onSelectSource: ((Source) -> Void)? = nil
    /// Invoked instead of mutating `model.showingSettings` during cover dismissal (`APPLE-9`).
    var onRequestSettings: (() -> Void)? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme

    @AppStorage("polarity.prefs.animeNo4k") private var animeNo4kPref = false

    @State private var subView: OverlaySubView = .list
    @State private var response: ScoredSourcesResponse?
    @State private var loading = true
    @State private var filter = SourceFilterState()
    @State private var hideAnime4k = false
    @State private var groupByAddon = false
    @State private var expandedSections: Set<String> = []
    @State private var activePlayback: PlaybackSessionRequest?
    @State private var downloadMessage: String?
    @State private var downloadError = false
    @State private var readinessByURL: [String: StreamReadiness] = [:]
    @State private var savedSourceURL: String?
    @State private var inspectedItem: InspectedSource?
    @State private var readinessTask: Task<Void, Never>?
    @State private var loadGeneration: UInt64 = 0
    @State private var hasPlayedFromOverlay = false
    @State private var deferredOpenSettings = false
    @State private var blockedByViewingLimit = false

    private struct InspectedSource: Identifiable {
        let id: String
        let item: ScoredSourceItem
    }

    private static func stableRowId(_ item: ScoredSourceItem, index: Int) -> String {
        "\(index)|\(item.rankPosition)|\(item.source.addon)|\(item.source.url)"
    }

    private var rawSources: [ScoredSourceItem] { response?.sources ?? [] }

    /// When Settings → Anime → Hide 4K Upscale Sources is on, hides 2160p anime releases while non-4K sources exist.
    private var anime4kHiddenCount: Int {
        guard request.isAnime && hideAnime4k else { return 0 }
        let non4k = rawSources.filter { $0.quality.resolution != 2160 }
        guard !non4k.isEmpty else { return 0 }
        return rawSources.count - non4k.count
    }

    private var allSources: [ScoredSourceItem] {
        guard anime4kHiddenCount > 0 else { return rawSources }
        return rawSources.filter { $0.quality.resolution != 2160 }
    }

    private var facets: SourceFacets {
        SourceFacets(items: allSources, filter: filter)
    }

    private var filteredSources: [ScoredSourceItem] {
        filter.apply(to: allSources)
    }

    private var configuredSort: SourceFilterState.Sort {
        SourceFilterState.sort(fromSetting: model.settings.sourceSort)
    }

    private var activeSecondaryCount: Int {
        (filter.language != nil ? 1 : 0)
            + (filter.origin != nil ? 1 : 0)
            + (filter.size != nil ? 1 : 0)
            + filter.tags.count
            + (filter.exactEpisode ? 1 : 0)
            + (filter.sort != configuredSort ? 1 : 0)
            + (groupByAddon ? 1 : 0)
    }

    private var enabledStreamAddons: [String] {
        model.addons.filter { !$0.disabled && $0.servesStreams }.map(\.name)
    }

    private func makeDefaultFilter(for items: [ScoredSourceItem]) -> SourceFilterState {
        SourceFilterState.defaultFilter(for: items, settings: model.settings)
    }

    private var backdropTint: Color {
        colorScheme == .light ? Color(white: 0.96).opacity(0.80) : Color.black.opacity(0.86)
    }

    private var opaqueBackdrop: Color {
        PolarColors.canvas
    }

    var body: some View {
        if request.autoStart && !downloadOnly && onSelectSource == nil {
            PlayerView(autoRequest: request, model: model)
        } else {
            pickerBody
        }
    }

    private var pickerBody: some View {
        ZStack {
            // Full-screen blurred glass backdrop adapting cleanly to Light & Dark mode
            Group {
                if reduceTransparency {
                    opaqueBackdrop
                } else {
                    Rectangle()
                        .fill(.ultraThinMaterial)
                        .overlay(backdropTint)
                }
            }
            .ignoresSafeArea()

            VStack(spacing: 0) {
                switch subView {
                case .list:
                    mainListContent
                case .addon:
                    addonPickerContent
                case .filters:
                    filtersPickerContent
                }
            }

            // Floating 58pt round Close / Done button at foot
            VStack {
                Spacer()
                Button {
                    if subView != .list {
                        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) {
                            subView = .list
                        }
                    } else {
                        dismiss()
                    }
                } label: {
                    Image(systemName: subView == .filters ? "checkmark" : "xmark")
                        .font(.polar(22, weight: .semibold))
                        .foregroundStyle(PolarColors.pillInk)
                        .frame(width: 58, height: 58)
                        .background(PolarColors.pillLight, in: Circle())
                        .shadow(color: .black.opacity(colorScheme == .light ? 0.18 : 0.4), radius: 14, y: 5)
                }
                .buttonStyle(.plain)
                .padding(.bottom, 26)
                .accessibilityLabel(subView == .filters ? "Done" : subView == .addon ? "Back to sources" : "Close")
            }
        }
        .presentationBackground(.clear)
        .fullScreenCover(item: $activePlayback, onDismiss: {
            loadSavedSourceURL()
        }) { playback in
            PlayerView(request: playback, model: model)
        }
        .sheet(item: $inspectedItem) { inspected in
            SourceInfoSheet(
                item: inspected.item,
                request: request,
                filter: filter,
                readiness: readinessByURL[inspected.item.source.url],
                isSaved: savedSourceURL == inspected.item.source.url
            )
            .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .task(id: "\(request.id)|\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)") {
            let viewing = ViewingLimit.active(for: model)
            if viewing.isRestricted {
                let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
                    request.card,
                    limit: viewing,
                    client: model.client,
                    allowNetworkRatings: true
                )
                guard !Task.isCancelled else { return }
                blockedByViewingLimit = !allowed
                if !allowed {
                    loading = false
                    response = nil
                    return
                }
            } else {
                blockedByViewingLimit = false
            }
            hideAnime4k = request.isAnime && animeNo4kPref
            loadSavedSourceURL()
            await loadSources()
            filter = makeDefaultFilter(for: allSources)
        }
        .onDisappear {
            readinessTask?.cancel()
            if deferredOpenSettings {
                deferredOpenSettings = false
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(350))
                    model.showingSettings = true
                }
            }
        }
    }

    private func requestOpenSettings() {
        if let onRequestSettings {
            onRequestSettings()
            dismiss()
        } else {
            deferredOpenSettings = true
            dismiss()
        }
    }

    // MARK: Main Sources List

    @ViewBuilder
    private var mainListContent: some View {
        VStack(spacing: 4) {
            ZStack {
                VStack(spacing: 4) {
                    Text(downloadOnly ? "Download Source" : "Sources")
                        .font(.polar(20, weight: .bold))
                        .tracking(-0.3)
                        .foregroundStyle(PolarColors.ink)

                    Text(request.subtitle ?? request.card.name)
                        .font(.polar(13, weight: .medium))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                        .frame(maxWidth: 250)
                }

                HStack {
                    Spacer()
                    Button {
                        Task { await loadSources() }
                    } label: {
                        Image(systemName: "arrow.clockwise")
                            .font(.polar(14, weight: .semibold))
                            .foregroundStyle(PolarColors.ink.opacity(loading ? 0.35 : 0.8))
                            .frame(width: 36, height: 36)
                            .background(PolarColors.fill3, in: Circle())
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(loading)
                    .accessibilityLabel("Refresh sources")
                }
            }
            .frame(maxWidth: 440)

            if let response, !response.sources.isEmpty {
                filterControls
                    .padding(.top, 10)
            }
        }
        .padding(.horizontal, 20)
        .padding(.top, 14)
        .padding(.bottom, 6)

        if blockedByViewingLimit {
            VStack {
                Spacer()
                PolarEmptyState(
                    icon: "hand.raised.fill",
                    title: ViewingLimit.notice,
                    message: "This title exceeds the active profile's viewing restrictions.",
                    actionTitle: "Close",
                    actionIcon: "xmark"
                ) {
                    dismiss()
                }
                Spacer()
                Spacer()
            }
        } else if loading && response == nil {
            loadingSkeletons
        } else if let response, response.asked.isEmpty {
            noAddonsEmptyState
        } else if let response, response.sources.isEmpty {
            if response.hidden > 0 {
                emptyStateView(
                    icon: "line.3.horizontal.decrease.circle",
                    title: "All Sources Filtered",
                    message: "All \(response.hidden) source\(response.hidden == 1 ? "" : "s") are hidden by your settings in Settings → Sources.",
                    primaryTitle: "Source Settings",
                    primaryIcon: "slider.horizontal.3",
                    secondaryTitle: "Try Again",
                    secondaryAction: { Task { await loadSources() } }
                ) {
                    requestOpenSettings()
                }
            } else if !response.failed.isEmpty {
                emptyStateView(
                    icon: "wifi.exclamationmark",
                    title: "Add-ons Didn't Respond",
                    message: "No response from \(response.failed.joined(separator: ", ")).",
                    primaryTitle: "Try Again",
                    primaryIcon: "arrow.clockwise",
                    secondaryTitle: "Manage Add-ons",
                    secondaryAction: {
                        requestOpenSettings()
                    }
                ) {
                    Task { await loadSources() }
                }
            } else {
                emptyStateView(
                    icon: "film.stack",
                    title: "No Sources Found",
                    message: "Installed add-ons returned no playable HTTP streams for this video.",
                    primaryTitle: "Try Again",
                    primaryIcon: "arrow.clockwise",
                    secondaryTitle: "Manage Add-ons",
                    secondaryAction: {
                        requestOpenSettings()
                    }
                ) {
                    Task { await loadSources() }
                }
            }
        } else if filteredSources.isEmpty {
            emptyStateView(
                icon: "line.3.horizontal.decrease.circle",
                title: "No Matching Sources",
                message: "None of the \(allSources.count) available sources match the active filters.",
                primaryTitle: "Clear Filters",
                primaryIcon: "xmark.circle"
            ) {
                withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) {
                    var cleared = SourceFilterState()
                    cleared.sort = configuredSort
                    cleared.hideNonMatching = model.settings.sourceFiltersHide
                    filter = cleared
                    groupByAddon = false
                }
            }
        } else {
            sourceRowsScrollView
        }
    }

    private var noAddonsEmptyState: some View {
        VStack {
            Spacer()
            PolarEmptyState(
                icon: "puzzlepiece.extension",
                title: "No Stream Add-ons Installed",
                message: "Polarity is a media player. Connect a compatible stream add-on in Settings → Add-ons to load playable sources for this title.",
                actionTitle: "Manage Add-ons",
                actionIcon: "puzzlepiece.extension"
            ) {
                requestOpenSettings()
            }
            Spacer()
            Spacer()
        }
    }

    @ViewBuilder
    private var sourceRowsScrollView: some View {
        let nonOtherEp = filteredSources.filter { !$0.source.otherEpisode }
        let matchedMain = filter.hideNonMatching ? nonOtherEp : nonOtherEp.filter { filter.matches($0) }
        let softOtherMain = filter.hideNonMatching ? [] : nonOtherEp.filter { !filter.matches($0) }
        let otherEpRows = filteredSources.filter { $0.source.otherEpisode }

        let showBest = !groupByAddon && filter.sort == .best && !matchedMain.isEmpty
        let bestPickIdx: Int? = {
            guard showBest else { return nil }
            return matchedMain.firstIndex(where: { readinessByURL[$0.source.url] != .notReady }) ?? 0
        }()
        let bestItem = bestPickIdx.map { matchedMain[$0] }
        let moreItems: [ScoredSourceItem] = {
            guard let bestPickIdx else { return matchedMain }
            return matchedMain.enumerated().compactMap { $0.offset == bestPickIdx ? nil : $0.element }
        }()

        ScrollView(showsIndicators: false) {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let downloadMessage {
                    HStack(spacing: 8) {
                        Image(systemName: downloadError ? "exclamationmark.triangle.fill" : "arrow.down.circle.fill")
                            .foregroundStyle(downloadError ? .orange : .green)
                        Text(downloadMessage)
                            .font(.polar(.caption, weight: .medium))
                            .foregroundStyle(PolarColors.ink)
                        Spacer()
                        if !downloadError {
                            Button("View") {
                                model.pendingLibrarySection = "Downloads"
                                model.selectedTab = .library
                                dismiss()
                            }
                            .font(.polar(.caption, weight: .bold))
                            .foregroundStyle(PolarColors.ink)
                            .frame(minHeight: 36)
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .padding(.bottom, 8)
                }

                if matchedMain.isEmpty && !softOtherMain.isEmpty {
                    VStack(spacing: 10) {
                        Text("No sources match every filter.")
                            .font(.polar(14))
                            .foregroundStyle(PolarColors.inkSecondary)
                        Button("Clear Filters") {
                            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.16)) {
                                var cleared = SourceFilterState()
                                cleared.sort = configuredSort
                                cleared.hideNonMatching = model.settings.sourceFiltersHide
                                filter = cleared
                                groupByAddon = false
                            }
                        }
                        .font(.polar(13, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .padding(.horizontal, 14)
                        .frame(minHeight: 44)
                        .background(PolarColors.fill3, in: Capsule())
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                }

                if groupByAddon && !matchedMain.isEmpty {
                    let grouped = groupedByAddon(matchedMain)
                    ForEach(grouped, id: \.addon) { group in
                        sectionKicker("\(group.addon) · \(group.items.count)")
                        ForEach(Array(group.items.enumerated()), id: \.offset) { idx, item in
                            if idx > 0 { rowHairline }
                            sourceRow(item, featured: false)
                                .id(Self.stableRowId(item, index: idx))
                        }
                    }
                } else {
                    if let bestItem {
                        sectionKicker("Best Match")
                        sourceRow(bestItem, featured: true)
                    }

                    if !moreItems.isEmpty {
                        sectionKicker(showBest ? "More Sources" : "All Sources")
                        ForEach(Array(moreItems.enumerated()), id: \.offset) { idx, item in
                            if idx > 0 { rowHairline }
                            sourceRow(item, featured: false)
                                .id(Self.stableRowId(item, index: idx))
                        }
                    }
                }

                if !softOtherMain.isEmpty {
                    sectionKicker("Other Sources")
                    ForEach(Array(softOtherMain.enumerated()), id: \.offset) { idx, item in
                        if idx > 0 { rowHairline }
                        sourceRow(item, featured: false)
                            .id(Self.stableRowId(item, index: idx))
                    }
                }

                if !otherEpRows.isEmpty {
                    sectionKicker("Other Episodes")
                    ForEach(Array(otherEpRows.enumerated()), id: \.offset) { idx, item in
                        if idx > 0 { rowHairline }
                        sourceRow(item, featured: false)
                            .id(Self.stableRowId(item, index: idx))
                    }
                }

                if let response,
                   loading || anime4kHiddenCount > 0 || response.hidden > 0 || !response.failed.isEmpty {
                    VStack(spacing: 5) {
                        if loading {
                            HStack(spacing: 6) {
                                ProgressView().controlSize(.mini).tint(PolarColors.inkSecondary)
                                Text("Refreshing sources…")
                                    .font(.polar(.caption))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                        }
                        if anime4kHiddenCount > 0 {
                            Button {
                                withAnimation(reduceMotion ? nil : .easeOut(duration: 0.16)) {
                                    hideAnime4k = false
                                }
                            } label: {
                                Text("\(anime4kHiddenCount) 4K upscale\(anime4kHiddenCount == 1 ? "" : "s") hidden by Anime settings · Show")
                                    .font(.polar(.caption, weight: .semibold))
                                    .foregroundStyle(PolarColors.ink)
                                    .frame(minHeight: 36)
                            }
                            .buttonStyle(.plain)
                        }
                        if response.hidden > 0 {
                            Text("\(response.hidden) more hidden by Settings → Sources")
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkTertiary)
                        }
                        if !response.failed.isEmpty {
                            Label("No response from \(response.failed.joined(separator: ", "))", systemImage: "exclamationmark.circle")
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkTertiary)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.top, 18)
                }
            }
            .frame(maxWidth: 440)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 20)
            .padding(.top, 12)
            .padding(.bottom, 124)
        }
        .refreshable {
            await loadSources()
        }
        .sensoryFeedback(.selection, trigger: filter)
        .mask(
            LinearGradient(
                stops: [
                    .init(color: .clear, location: 0.0),
                    .init(color: .black, location: 0.03),
                    .init(color: .black, location: 0.84),
                    .init(color: .clear, location: 1.0),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
        )
    }

    private func groupedByAddon(_ items: [ScoredSourceItem]) -> [(addon: String, items: [ScoredSourceItem])] {
        var order: [String] = []
        var buckets: [String: [ScoredSourceItem]] = [:]
        for item in items {
            let key = item.source.addon.isEmpty ? "Unknown Add-on" : item.source.addon
            if buckets[key] == nil { order.append(key) }
            buckets[key, default: []].append(item)
        }
        return order.map { ($0, buckets[$0] ?? []) }
    }

    private func sourceRow(_ item: ScoredSourceItem, featured: Bool) -> some View {
        let dl = model.downloadForVideo(request.videoId)
        let isDownloaded = dl?.state == .done && dl?.url == item.source.url
        return CardlessSourceRow(
            item: item,
            featured: featured,
            isCurrent: item.source.url == currentSourceURL,
            isSaved: savedSourceURL == item.source.url && item.source.url != currentSourceURL,
            readiness: readinessByURL[item.source.url],
            downloadOnly: downloadOnly,
            isDownloaded: isDownloaded,
            showDownload: !downloadOnly && onSelectSource == nil,
            onPick: {
                if downloadOnly {
                    startDownload(item.source)
                } else {
                    select(item.source)
                }
            },
            onDownload: { startDownload(item.source) },
            onInspect: { inspectedItem = InspectedSource(id: "\(item.rankPosition)|\(item.source.url)", item: item) }
        )
    }

    private var filterControls: some View {
        let f = facets
        let addonName = filter.addon
        return VStack(spacing: 8) {
            // Equal-width quality pills: All and the resolutions these sources come in.
            if f.resolutions.count > 1 || filter.resolution != .all {
                HStack(spacing: 6) {
                    qualityPill("All", selected: filter.resolution == .all) { filter.resolution = .all }
                    ForEach(f.resolutions) { opt in
                        let res = SourceFilterState.ResolutionFilter(rawValue: opt.key) ?? .all
                        qualityPill(opt.label, selected: filter.resolution == res, dim: opt.count == 0) {
                            filter.resolution = filter.resolution == res ? .all : res
                        }
                    }
                }
            }

            HStack(spacing: 8) {
                if f.addons.count > 1 {
                    Button {
                        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) { subView = .addon }
                    } label: {
                        HStack {
                            Image(systemName: "puzzlepiece.extension")
                                .font(.polar(12, weight: .semibold))
                            Text(addonName ?? "All add-ons")
                                .lineLimit(1)
                            Spacer(minLength: 4)
                            Image(systemName: "chevron.down")
                                .font(.polar(11, weight: .bold))
                        }
                        .font(.polar(14, weight: .semibold))
                        .foregroundStyle(addonName != nil ? PolarColors.ink : PolarColors.inkSecondary)
                        .padding(.horizontal, 14)
                        .frame(maxWidth: .infinity)
                        .frame(minHeight: 44)
                        .background(addonName != nil ? PolarColors.fill4 : PolarColors.fill2, in: Capsule())
                    }
                    .buttonStyle(.plain)
                }

                Button {
                    withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) { subView = .filters }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "line.3.horizontal.decrease")
                            .font(.polar(13, weight: .semibold))
                        Text("Filters")
                        if activeSecondaryCount > 0 {
                            Text("\(activeSecondaryCount)")
                                .font(.polar(11, weight: .bold).monospacedDigit())
                                .foregroundStyle(PolarColors.pillInk)
                                .padding(.horizontal, 5.5)
                                .frame(height: 18)
                                .background(PolarColors.pillLight, in: Capsule())
                        }
                    }
                    .font(.polar(14, weight: .semibold))
                    .foregroundStyle(activeSecondaryCount > 0 ? PolarColors.ink : PolarColors.inkSecondary)
                    .frame(maxWidth: .infinity)
                    .frame(minHeight: 44)
                    .background(activeSecondaryCount > 0 ? PolarColors.fill4 : PolarColors.fill2, in: Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(activeSecondaryCount > 0 ? "Filters, \(activeSecondaryCount) on" : "Filters")
            }

            // What narrows the list besides the picture, each with its own undo (`ph-src-active`).
            let active = activeChips
            if !active.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(active, id: \.key) { chip in
                            Button {
                                withAnimation(reduceMotion ? nil : .easeOut(duration: 0.16)) { chip.clear() }
                            } label: {
                                HStack(spacing: 5) {
                                    Text(chip.label)
                                    Image(systemName: "xmark")
                                        .font(.polar(9, weight: .heavy))
                                }
                                .font(.polar(12.5, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .padding(.horizontal, 12)
                                .frame(height: 34)
                                .background(PolarColors.fill3, in: Capsule())
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Remove filter \(chip.label)")
                        }
                        if active.count >= 2 {
                            Button("Clear") {
                                withAnimation(reduceMotion ? nil : .easeOut(duration: 0.16)) {
                                    let keepRes = filter.resolution
                                    let keepAddon = filter.addon
                                    var cleared = SourceFilterState()
                                    cleared.sort = configuredSort
                                    cleared.hideNonMatching = model.settings.sourceFiltersHide
                                    cleared.resolution = keepRes
                                    cleared.addon = keepAddon
                                    filter = cleared
                                    groupByAddon = false
                                }
                            }
                            .font(.polar(12.5, weight: .semibold))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .padding(.horizontal, 10)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
        }
        .frame(maxWidth: 440)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: filter)
    }

    private struct ActiveChip {
        let key: String
        let label: String
        let clear: () -> Void
    }

    private var activeChips: [ActiveChip] {
        var out: [ActiveChip] = []
        if let lang = filter.language {
            out.append(ActiveChip(key: "lang", label: SourceFilterState.languageLabel(lang)) { filter.language = nil })
        }
        if let origin = filter.origin {
            out.append(ActiveChip(key: "origin", label: origin) { filter.origin = nil })
        }
        if let size = filter.size {
            out.append(ActiveChip(key: "size", label: size.label) { filter.size = nil })
        }
        for (key, label) in SourceFilterState.tagLabels where filter.tags.contains(key) {
            out.append(ActiveChip(key: "tag:\(key)", label: label) { filter.tags.remove(key) })
        }
        if filter.exactEpisode {
            out.append(ActiveChip(key: "exact", label: "This episode only") { filter.exactEpisode = false })
        }
        if groupByAddon {
            out.append(ActiveChip(key: "group", label: "Grouped by add-on") { groupByAddon = false })
        }
        if filter.sort != configuredSort {
            out.append(ActiveChip(key: "sort", label: filter.sort.rawValue) { filter.sort = configuredSort })
        }
        return out
    }

    private func qualityPill(_ label: String, selected: Bool, dim: Bool = false, action: @escaping () -> Void) -> some View {
        Button {
            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.16)) { action() }
        } label: {
            Text(label)
                .font(.polar(14, weight: selected ? .bold : .semibold))
                .foregroundStyle(selected ? PolarColors.pillInk : PolarColors.ink.opacity(dim ? 0.38 : 0.78))
                .frame(maxWidth: .infinity)
                .frame(minHeight: 44)
                .background(selected ? PolarColors.pillLight : PolarColors.fill2, in: Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    // MARK: Add-on Sub-View

    private var addonPickerContent: some View {
        VStack(spacing: 0) {
            Text("Add-on")
                .font(.polar(20, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.top, 22)
                .padding(.bottom, 16)

            ScrollView(showsIndicators: false) {
                VStack(spacing: 6) {
                    addonOptionButton(label: "All add-ons", count: nil, selected: filter.addon == nil) {
                        filter.addon = nil
                        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) { subView = .list }
                    }
                    ForEach(facets.addons) { item in
                        addonOptionButton(label: item.label, count: item.count, selected: filter.addon == item.key) {
                            filter.addon = filter.addon == item.key ? nil : item.key
                            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) { subView = .list }
                        }
                    }
                }
                .padding(.top, 24)
                .padding(.bottom, 130)
            }
        }
    }

    private func addonOptionButton(label: String, count: Int?, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(label)
                    .font(.polar(selected ? 22 : 18, weight: selected ? .bold : .medium))
                    .foregroundStyle(selected ? PolarColors.ink : PolarColors.inkSecondary)
                if let count {
                    Text("\(count)")
                        .font(.polar(selected ? 14 : 13, weight: .medium).monospacedDigit())
                        .foregroundStyle(selected ? PolarColors.inkSecondary : PolarColors.inkTertiary)
                }
            }
            .padding(.vertical, 12)
            .padding(.horizontal, 24)
            .frame(minHeight: 44)
        }
        .buttonStyle(.plain)
    }

    // MARK: Filters Sub-View

    private var filtersPickerContent: some View {
        let f = facets
        let matchedCount = filter.hideNonMatching ? filteredSources.count : filteredSources.filter { filter.matches($0) }.count
        return VStack(spacing: 0) {
            ZStack {
                VStack(spacing: 4) {
                    Text("Filters")
                        .font(.polar(20, weight: .bold))
                        .foregroundStyle(PolarColors.ink)
                    Text("\(matchedCount) matching source\(matchedCount == 1 ? "" : "s")")
                        .font(.polar(13, weight: .medium).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                        .contentTransition(.numericText())
                }
                if activeSecondaryCount > 0 {
                    HStack {
                        Spacer()
                        Button("Reset") {
                            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.16)) {
                                let keepRes = filter.resolution
                                let keepAddon = filter.addon
                                var reset = SourceFilterState()
                                reset.sort = configuredSort
                                reset.hideNonMatching = model.settings.sourceFiltersHide
                                reset.resolution = keepRes
                                reset.addon = keepAddon
                                filter = reset
                                groupByAddon = false
                            }
                        }
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .frame(minHeight: 44)
                    }
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 20)
            .padding(.bottom, 16)

            ScrollView(showsIndicators: false) {
                VStack(alignment: .leading, spacing: 24) {
                    filterSection("Sort", options: SourceFilterState.Sort.allCases.map { ($0.rawValue, $0.rawValue, nil as Int?) }, isOn: { filter.sort.rawValue == $0 }) { key in
                        filter.sort = SourceFilterState.Sort(rawValue: key) ?? configuredSort
                    }

                    if f.addons.count > 1 {
                        filterSection("Grouping", options: [("flat", "Combined list", nil), ("addon", "Group by add-on", nil)], isOn: { ($0 == "addon") == groupByAddon }) { key in
                            groupByAddon = (key == "addon")
                        }
                    }

                    if f.languages.count > 1 {
                        filterSection("Audio", options: [("", "Any", nil)] + f.languages.map { ($0.key, $0.label, $0.count) }, isOn: { ($0.isEmpty && filter.language == nil) || filter.language == $0 }) { key in
                            filter.language = key.isEmpty || filter.language == key ? nil : key
                        }
                    }

                    if f.origins.count > 1 {
                        filterSection("Source", options: [("", "Any", nil)] + f.origins.map { ($0.key, $0.label, $0.count) }, isOn: { ($0.isEmpty && filter.origin == nil) || filter.origin == $0 }) { key in
                            filter.origin = key.isEmpty || filter.origin == key ? nil : key
                        }
                    }

                    if f.maxGB > 2 {
                        let presets = SourceFilterState.sizePresets.filter { $0.low < f.maxGB }
                        filterSection("Size", options: [("", "Any size", nil)] + presets.map { ($0.label, $0.label, nil) }, isOn: { ($0.isEmpty && filter.size == nil) || filter.size?.label == $0 }) { key in
                            let preset = presets.first { $0.label == key }
                            filter.size = preset == nil || filter.size == preset ? nil : preset
                        }
                    }

                    if !f.tags.isEmpty {
                        filterSection("Features", options: f.tags.map { ($0.key, $0.label, filter.tags.contains($0.key) ? nil : $0.count) }, isOn: { filter.tags.contains($0) }) { key in
                            if filter.tags.contains(key) { filter.tags.remove(key) } else { filter.tags.insert(key) }
                        }
                    }

                    if allSources.contains(where: { $0.source.otherEpisode }) {
                        filterSection("Episode", options: [("exact", "This episode only", nil)], isOn: { _ in filter.exactEpisode }) { _ in
                            filter.exactEpisode.toggle()
                        }
                    }

                    if let hidden = response?.hidden, hidden > 0 {
                        Text("\(hidden) more hidden by Settings → Sources")
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkTertiary)
                    }
                }
                .frame(maxWidth: 440, alignment: .leading)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 20)
                .padding(.top, 12)
                .padding(.bottom, 130)
            }
        }
    }

    /// A section of chips, folded behind "Show all" past eight (`FILTER_FOLD`), the chosen ones always shown.
    private func filterSection(
        _ label: String,
        options: [(key: String, label: String, count: Int?)],
        isOn: @escaping (String) -> Bool,
        pick: @escaping (String) -> Void
    ) -> some View {
        let fold = 8
        let expanded = expandedSections.contains(label)
        let shown = expanded || options.count <= fold + 1 ? options : options.enumerated().filter { $0.offset < fold || isOn($0.element.key) }.map(\.element)
        return VStack(alignment: .leading, spacing: 10) {
            sectionKicker(label)
            FlowLayout(spacing: 8) {
                ForEach(shown, id: \.key) { opt in
                    filterChip(opt.label, count: opt.count, active: isOn(opt.key)) {
                        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.16)) { pick(opt.key) }
                    }
                }
                if options.count > fold + 1 {
                    Button(expanded ? "Show less" : "Show all \(options.count)") {
                        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) {
                            if expanded { expandedSections.remove(label) } else { expandedSections.insert(label) }
                        }
                    }
                    .font(.polar(13, weight: .semibold))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .padding(.horizontal, 8)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
            }
        }
    }

    private func filterChip(_ label: String, count: Int? = nil, active: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Text(label)
                if let count {
                    Text("\(count)")
                        .font(.polar(12, weight: .medium).monospacedDigit())
                        .foregroundStyle(active ? PolarColors.pillInk.opacity(0.6) : PolarColors.inkTertiary)
                }
            }
            .font(.polar(14, weight: active ? .bold : .semibold))
            .foregroundStyle(active ? PolarColors.pillInk : PolarColors.ink.opacity(count == 0 ? 0.38 : 0.85))
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            .background(active ? PolarColors.pillLight : PolarColors.fill2, in: Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    // MARK: Skeletons, Empty States & Helpers

    private var loadingSkeletons: some View {
        VStack(spacing: 0) {
            ForEach(0..<5, id: \.self) { i in
                HStack(spacing: 12) {
                    PolarSkeleton(cornerRadius: 9)
                        .frame(width: 18, height: 18)
                    VStack(alignment: .leading, spacing: 7) {
                        PolarSkeleton(cornerRadius: 7)
                            .frame(width: i == 0 ? 170 : 130, height: i == 0 ? 16 : 14)
                        PolarSkeleton(cornerRadius: 5)
                            .frame(width: i == 0 ? 250 : 210, height: 11)
                    }
                    Spacer()
                    PolarSkeleton(cornerRadius: 6)
                        .frame(width: 46, height: 13)
                }
                .frame(minHeight: 62)
                .padding(.horizontal, 20)
            }

            if !enabledStreamAddons.isEmpty {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small).tint(PolarColors.inkSecondary)
                    Text("Asking \(enabledStreamAddons.prefix(3).joined(separator: ", "))\(enabledStreamAddons.count > 3 ? " + \(enabledStreamAddons.count - 3) more" : "")…")
                        .font(.polar(13, weight: .medium))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                }
                .padding(.top, 18)
                .padding(.horizontal, 20)
            }

            Spacer()
        }
        .frame(maxWidth: 440)
        .padding(.top, 20)
    }

    private func emptyStateView(
        icon: String = "film.stack",
        title: String? = nil,
        message: String,
        primaryTitle: String,
        primaryIcon: String,
        secondaryTitle: String? = nil,
        secondaryAction: (() -> Void)? = nil,
        action: @escaping () -> Void
    ) -> some View {
        VStack {
            Spacer()
            PolarEmptyState(
                icon: icon,
                title: title ?? "No Sources",
                message: message,
                actionTitle: primaryTitle,
                actionIcon: primaryIcon,
                action: action,
                secondaryTitle: secondaryTitle,
                secondaryAction: secondaryAction
            )
            Spacer()
            Spacer()
        }
    }

    private func sectionKicker(_ title: String) -> some View {
        Text(title.uppercased())
            .font(.polar(11, weight: .semibold))
            .tracking(0.9)
            .foregroundStyle(PolarColors.inkTertiary)
            .padding(.top, 18)
            .padding(.bottom, 6)
    }

    private var rowHairline: some View {
        Rectangle()
            .fill(PolarColors.hairline)
            .frame(height: 0.75)
            .padding(.leading, 28)
    }

    private func select(_ source: Source) {
        guard !blockedByViewingLimit else { return }
        if let onSelectSource {
            onSelectSource(source)
            dismiss()
        } else {
            let savedResume = model.progressForVideo(metaId: request.card.id, videoId: request.videoId)
            let effectiveResumeAt: Double
            if savedResume > 0 {
                effectiveResumeAt = savedResume
            } else if hasPlayedFromOverlay {
                effectiveResumeAt = 0
            } else {
                effectiveResumeAt = request.resumeAt
            }
            hasPlayedFromOverlay = true
            activePlayback = PlaybackSessionRequest(
                card: request.card,
                videoId: request.videoId,
                subtitle: request.subtitle,
                season: request.season,
                episode: request.episode,
                episodeTitle: request.episodeTitle,
                source: source,
                resumeAt: effectiveResumeAt,
                episodes: request.episodes,
                isAnime: request.isAnime
            )
        }
    }

    private func startDownload(_ source: Source) {
        do {
            _ = try model.startDownload(source: source, request: request)
            downloadError = false
            downloadMessage = "Started download — check Library → Downloads."
        } catch {
            downloadError = true
            downloadMessage = error.localizedDescription
        }
    }

    private func loadSavedSourceURL() {
        guard let client = model.client else { return }
        let items = client.progressFor(metaId: request.card.id)
        guard let match = items.first(where: { $0.videoId == request.videoId }),
              let data = match.streamJson.data(using: .utf8),
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let url = json["url"] as? String, !url.isEmpty else {
            savedSourceURL = nil
            return
        }
        savedSourceURL = url
    }

    private func loadSources() async {
        loadGeneration &+= 1
        let generation = loadGeneration
        guard let client = model.client else {
            loading = false
            return
        }
        loading = true
        readinessTask?.cancel()
        readinessByURL = [:]
        let result = await client.sourcesFor(
            kind: request.card.kind,
            videoId: request.videoId,
            device: model.currentDeviceCapabilities(),
            runtimeSec: request.runtimeSec,
            connectionMbps: nil,
            isAnime: request.isAnime
        )
        guard !Task.isCancelled, generation == loadGeneration else { return }
        response = result
        loading = false

        // Probe readiness for the top 6 candidates concurrently (`READY_CHECKS` in SourcesOverlay.tsx).
        let topCandidates = result.sources.filter { !$0.source.otherEpisode }.prefix(6)
        guard !topCandidates.isEmpty else { return }
        readinessTask = Task {
            await withTaskGroup(of: (String, StreamReadiness).self) { group in
                for item in topCandidates {
                    let url = item.source.url
                    let headers = item.source.headers
                    group.addTask {
                        let status = await client.streamReady(url: url, headers: headers)
                        return (url, status)
                    }
                }
                for await (url, status) in group {
                    if Task.isCancelled { break }
                    await MainActor.run {
                        guard generation == loadGeneration else { return }
                        readinessByURL[url] = status
                    }
                }
            }
        }
    }

    static func parseSizeLabel(_ source: Source) -> String? {
        let combined = "\(source.label) \(source.text)"
        let pattern = #"(\d+(?:\.\d+)?)\s*(GB|MB|GiB|MiB)"#
        guard let regex = try? NSRegularExpression(pattern: pattern, options: .caseInsensitive),
              let match = regex.firstMatch(in: combined, range: NSRange(combined.startIndex..., in: combined)),
              let range = Range(match.range, in: combined) else {
            return nil
        }
        return String(combined[range]).replacingOccurrences(of: "GiB", with: "GB").replacingOccurrences(of: "MiB", with: "MB")
    }

    static func parseSizeGB(_ source: Source) -> Double? {
        guard let label = parseSizeLabel(source) else { return nil }
        let upper = label.uppercased()
        let num = Double(upper.components(separatedBy: CharacterSet(charactersIn: "0123456789.").inverted).joined()) ?? 0
        if upper.contains("MB") { return num / 1024.0 }
        return num
    }
}

/// Cardless 3-column source row mirroring `.ph-src-row` in `sources-overlay.css`:
/// `[lead icon] [title + crisp outlined micro-badges + detail + match reason] [size + download]`.
private struct CardlessSourceRow: View {
    let item: ScoredSourceItem
    let featured: Bool
    let isCurrent: Bool
    let isSaved: Bool
    let readiness: StreamReadiness?
    let downloadOnly: Bool
    let isDownloaded: Bool
    let showDownload: Bool
    let onPick: () -> Void
    let onDownload: () -> Void
    let onInspect: () -> Void

    /// The row's name (its resolution) and crisp micro-badges (`sourceBadges` in sources.ts), from what the
    /// core's ranker read off the source rather than guessed from its text.
    private var cleanTitleAndBadges: (title: String, badges: [(label: String, highlight: Bool, bad: Bool)]) {
        let q = item.quality
        let title: String = {
            switch q.resolution {
            case 2160: return "4K"
            case .some(let r): return "\(r)p"
            case .none: return item.source.label.isEmpty ? item.source.addon : item.source.label.components(separatedBy: " · ").first ?? item.source.label
            }
        }()
        let has = Set(SourceFilterState.tagsOf(q))
        var out: [(String, Bool, Bool)] = []
        if has.contains("dv") { out.append(("DV", true, false)) }
        if has.contains("hdr10+") { out.append(("HDR10+", true, false)) } else if !has.contains("dv") && has.contains("hdr") { out.append(("HDR", true, false)) }
        if has.contains("atmos") { out.append(("Atmos", false, false)) } else if has.contains("truehd") { out.append(("TrueHD", false, false)) } else if has.contains("dts:x") { out.append(("DTS:X", false, false)) } else if has.contains("dts-hd") { out.append(("DTS-HD", false, false)) }
        if has.contains("7.1") { out.append(("7.1", false, false)) } else if has.contains("5.1") { out.append(("5.1", false, false)) }
        if has.contains("av1") { out.append(("AV1", false, false)) } else if has.contains("hevc") { out.append(("HEVC", false, false)) }
        if has.contains("remux") { out.append(("Remux", false, false)) }
        if has.contains("imax") { out.append(("IMAX", false, false)) }
        if q.lowQualitySource { out.append(("CAM", false, true)) }
        var capped = Array(out.prefix(isSaved ? 4 : 5))
        if isSaved { capped.append(("Last Played", true, false)) }
        return (title, capped)
    }

    private var sizeText: String? {
        if let bytes = item.quality.sizeBytes, bytes > 0 {
            let gb = Double(bytes) / 1e9
            return gb >= 1 ? String(format: gb >= 10 ? "%.0f GB" : "%.1f GB", gb) : String(format: "%.0f MB", Double(bytes) / 1e6)
        }
        return SourcesOverlayView.parseSizeLabel(item.source)
    }

    private var readinessLabel: String? {
        switch readiness {
        case .ready: return nil
        case .slow: return "May buffer"
        case .notReady: return "Unavailable"
        case .unchecked, .none: return nil
        }
    }

    var body: some View {
        let sizeText = self.sizeText
        let parsed = cleanTitleAndBadges
        let titleText = parsed.title
        let badges = parsed.badges
        let isNotReady = readiness == .notReady
        let isReady = readiness == .ready
        let detailText: String = {
            var parts: [String] = []
            if isCurrent {
                parts.append("Playing")
            } else if let readinessLabel {
                parts.append(readinessLabel)
            }
            if !item.source.addon.isEmpty {
                parts.append(item.source.addon)
            }
            let firstLine = item.source.text
                .components(separatedBy: .newlines)
                .map { $0.trimmingCharacters(in: .whitespaces) }
                .first { !$0.isEmpty }
            if let firstLine, firstLine != item.source.addon { parts.append(firstLine) }
            if let origin = item.quality.source, !parts.contains(where: { $0.contains(origin) }) { parts.append(origin) }
            let langs = item.quality.languages.filter { $0 != "en" }
            if !langs.isEmpty { parts.append(langs.prefix(2).map(SourceFilterState.languageLabel).joined(separator: ", ")) }
            return parts.joined(separator: " · ")
        }()

        HStack(spacing: 10) {
            Button(action: onPick) {
                HStack(spacing: 10) {
                    // Lead icon column (18pt fixed)
                    Group {
                        if isCurrent {
                            Image(systemName: "checkmark")
                                .font(.polar(13, weight: .bold))
                                .foregroundStyle(PolarColors.ink)
                        } else if isNotReady {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.polar(12))
                                .foregroundStyle(.orange.opacity(0.85))
                        } else if isReady {
                            Image(systemName: "bolt.fill")
                                .font(.polar(13))
                                .foregroundStyle(Color(hex: 0x34C759))
                        } else if featured {
                            Image(systemName: "bolt.fill")
                                .font(.polar(13))
                                .foregroundStyle(PolarColors.ink)
                        } else if downloadOnly {
                            Image(systemName: "arrow.down.to.line")
                                .font(.polar(13, weight: .semibold))
                                .foregroundStyle(PolarColors.inkSecondary)
                        } else {
                            Color.clear
                        }
                    }
                    .frame(width: 18)

                    // Center text + crisp outlined micro-badges (wraps cleanly on narrow screens / AX Dynamic Type)
                    VStack(alignment: .leading, spacing: 4) {
                        FlowLayout(spacing: 6) {
                            Text(titleText)
                                .font(.polar(featured ? 17 : 16, weight: (featured || isCurrent) ? .bold : .semibold))
                                .tracking(-0.2)
                                .foregroundStyle(featured || isCurrent ? PolarColors.ink : PolarColors.ink.opacity(isNotReady ? 0.5 : 0.9))
                                .lineLimit(1)
                                .fixedSize()

                            ForEach(badges, id: \.label) { badge in
                                Text(badge.label)
                                    .font(.polar(10.5, weight: .semibold))
                                    .tracking(0.2)
                                    .foregroundStyle(
                                        badge.bad ? PolarColors.danger
                                            : badge.highlight ? PolarColors.ink
                                            : PolarColors.inkSecondary
                                    )
                                    .lineLimit(1)
                                    .fixedSize()
                                    .padding(.horizontal, 5)
                                    .frame(height: 18)
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                                            .strokeBorder(
                                                badge.bad ? PolarColors.danger.opacity(0.5)
                                                    : badge.highlight ? PolarColors.hairlineStrong
                                                    : PolarColors.hairline,
                                                lineWidth: 0.9
                                            )
                                    )
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)

                        if !detailText.isEmpty {
                            Text(detailText)
                                .font(.polar(13, weight: .medium))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                        }

                        if featured && !item.reasons.isEmpty {
                            Text(item.reasons.prefix(3).joined(separator: " · "))
                                .font(.polar(12, weight: .medium))
                                .foregroundStyle(PolarColors.inkTertiary)
                                .lineLimit(1)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .layoutPriority(1)

                    if let sizeText {
                        Text(sizeText)
                            .font(.polar(13.5, weight: .semibold).monospacedDigit())
                            .foregroundStyle(featured ? PolarColors.ink : PolarColors.inkSecondary)
                            .fixedSize()
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if showDownload {
                Button(action: onDownload) {
                    Image(systemName: isDownloaded ? "arrow.down.circle.fill" : "arrow.down.to.line")
                        .font(.polar(15, weight: .semibold))
                        .foregroundStyle(isDownloaded ? Color.green : PolarColors.inkSecondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(isDownloaded ? "Downloaded" : "Download Source")
            }
        }
        .opacity(isNotReady ? 0.62 : 1)
        .padding(.vertical, featured ? 13 : 12)
        .contextMenu {
            Button(action: onPick) {
                Label(downloadOnly ? "Download This Source" : "Play This Source", systemImage: downloadOnly ? "arrow.down.to.line" : "play.fill")
            }
            if showDownload {
                Button(action: onDownload) {
                    Label("Download Source", systemImage: "arrow.down.to.line")
                }
            }
            Button(action: onInspect) {
                Label("Source Info", systemImage: "info.circle")
            }
        }
    }
}

// MARK: - Source Info Sheet & Redaction (`src/lib/playback/sourceInfo.ts`)

/// Redacts stream URLs, tokens, query values, LAN hosts, and secret-like path segments before showing or
/// copying source details (AGENTS.md rule 10 & `src/lib/playback/sourceInfo.ts`).
private enum SourceRedactor {
    static let mask = "•••"

    private static let secretWords: Set<String> = [
        "apikey", "api-key", "api_key", "key", "token", "access-token", "access_token",
        "auth", "authorization", "secret", "password", "passwd", "pass", "pwd",
        "session", "sid", "sig", "signature", "credential", "credentials", "bearer", "cookie",
    ]

    static func looksSecret(_ segment: String) -> Bool {
        let decoded = segment.removingPercentEncoding ?? segment
        if decoded.contains("{") || decoded.contains("}") { return true }
        if decoded.range(of: #"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b"#, options: .regularExpression) != nil {
            return true
        }
        if decoded.count >= 24 && !decoded.contains(".") && !decoded.contains(" ") { return true }
        if decoded.range(of: #"^[0-9a-fA-F]{16,}$"#, options: .regularExpression) != nil { return true }
        if decoded.count >= 16 && decoded.range(of: #"\d"#, options: .regularExpression) != nil && decoded.range(of: #"[A-Za-z]"#, options: .regularExpression) != nil && !decoded.contains(" ") && !decoded.contains(".") {
            return true
        }
        return false
    }

    static func hostLabel(_ url: URL) -> String {
        guard let host = url.host?.lowercased(), !host.isEmpty else { return mask }
        if host == "localhost" || host == "127.0.0.1" || host == "::1" { return "this-computer" }
        if host.hasSuffix(".local") || host.hasSuffix(".lan") || host.hasSuffix(".home") || host.hasSuffix(".internal") {
            return "a-device-on-your-network"
        }
        let octets = host.split(separator: ".").compactMap { Int($0) }
        if octets.count == 4 {
            let a = octets[0], b = octets[1]
            if a == 10 || a == 127 || (a == 172 && (16...31).contains(b)) || (a == 192 && b == 168) || (a == 169 && b == 254) {
                return "a-device-on-your-network"
            }
        }
        if let port = url.port { return "\(host):\(port)" }
        return host
    }

    static func maskURL(_ raw: String) -> String {
        guard let url = URL(string: raw), let scheme = url.scheme else { return mask }
        if scheme == "file" { return "file://~/" + mask }
        guard url.host != nil else { return "\(scheme):\(mask)" }

        let comps = URLComponents(url: url, resolvingAgainstBaseURL: false)
        let rawSegments = url.path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        var maskedSegments: [String] = []
        for (i, seg) in rawSegments.enumerated() {
            let prevSecret = i > 0 && secretWords.contains(rawSegments[i - 1].lowercased())
            if !seg.isEmpty && (looksSecret(seg) || prevSecret) {
                maskedSegments.append(mask)
            } else {
                maskedSegments.append(seg.removingPercentEncoding ?? seg)
            }
        }
        let path = maskedSegments.joined(separator: "/")
        let query: String = {
            guard let items = comps?.queryItems, !items.isEmpty else { return "" }
            let keys = Array(Set(items.map { looksSecret($0.name) ? mask : $0.name })).sorted()
            return "?" + keys.map { "\($0)=\(mask)" }.joined(separator: "&")
        }()
        let creds = (url.user != nil || url.password != nil) ? "\(mask)@" : ""
        let frag = url.fragment != nil ? "#\(mask)" : ""
        return "\(scheme)://\(creds)\(hostLabel(url))\(path)\(query)\(frag)"
    }

    static func maskText(_ text: String) -> String {
        var out = text
        if let urlRegex = try? NSRegularExpression(pattern: #"\b[a-zA-Z][a-zA-Z0-9+.-]*://[^\s"'<>()]+"#) {
            let matches = urlRegex.matches(in: out, range: NSRange(out.startIndex..., in: out)).reversed()
            for m in matches {
                if let r = Range(m.range, in: out) {
                    out.replaceSubrange(r, with: maskURL(String(out[r])))
                }
            }
        }
        if let homeRegex = try? NSRegularExpression(pattern: #"(?:/home/|/Users/|[A-Za-z]:\\Users\\)[^\s/\\"']+"#) {
            out = homeRegex.stringByReplacingMatches(in: out, range: NSRange(out.startIndex..., in: out), withTemplate: "~")
        }
        return out
    }
}

/// Inspectable details sheet for a source row (long-press → Source Info), strictly masked.
private struct SourceInfoSheet: View {
    let item: ScoredSourceItem
    let request: SourceSheetRequest
    let filter: SourceFilterState
    let readiness: StreamReadiness?
    let isSaved: Bool

    @Environment(\.dismiss) private var dismiss
    @State private var copied = false

    private var sections: [(title: String, rows: [(label: String, value: String)])] {
        let s = item.source
        let q = item.quality
        var out: [(String, [(String, String)])] = []

        var fromAddon: [(String, String)] = []
        if !s.addon.isEmpty { fromAddon.append(("Add-on", s.addon)) }
        if !s.label.isEmpty { fromAddon.append(("Label", SourceRedactor.maskText(s.label))) }
        if !s.text.isEmpty { fromAddon.append(("Description", SourceRedactor.maskText(s.text))) }
        fromAddon.append(("URL", SourceRedactor.maskURL(s.url)))
        for h in s.headers {
            fromAddon.append(("Request header \(SourceRedactor.maskText(h.name))", SourceRedactor.mask))
        }
        out.append(("From the Add-on", fromAddon))

        var parsed: [(String, String)] = []
        if let res = q.resolution {
            parsed.append(("Resolution", res == 2160 ? "4K (2160p)" : "\(res)p"))
        }
        let hdrText: String? = q.dolbyVision && q.hdr10Plus ? "Dolby Vision · HDR10+"
            : q.dolbyVision ? "Dolby Vision"
            : q.hdr10Plus ? "HDR10+"
            : q.hdr ? "HDR" : nil
        if let hdrText { parsed.append(("HDR", hdrText)) }
        if let codec = q.codec, !codec.isEmpty { parsed.append(("Codec", codec)) }
        if let bytes = q.sizeBytes, bytes > 0 {
            let gb = Double(bytes) / 1e9
            parsed.append(("Size", gb >= 1 ? String(format: "%.2f GB", gb) : String(format: "%.0f MB", Double(bytes) / 1e6)))
        }
        if !q.languages.isEmpty {
            parsed.append(("Audio languages", q.languages.map(SourceFilterState.languageLabel).joined(separator: ", ")))
        }
        if !q.tags.isEmpty { parsed.append(("Tags", q.tags.joined(separator: ", "))) }
        if let origin = q.source, !origin.isEmpty { parsed.append(("Release origin", origin)) }
        if q.lowQualitySource { parsed.append(("CAM / Telesync", "Yes, never auto-picked")) }
        if s.otherEpisode { parsed.append(("Another episode", "Yes, listed last")) }
        if isSaved { parsed.append(("Saved", "Last played source for this video")) }
        if let readiness {
            let label = switch readiness {
            case .ready: "Ready (instant)"
            case .slow: "Slow response (may buffer)"
            case .notReady: "Unavailable"
            case .unchecked: "Unchecked"
            }
            parsed.append(("Readiness", label))
        }
        out.append(("What Polarity Read", parsed))

        var ranking: [(String, String)] = [
            ("Rank", "#\(item.rankPosition)"),
            ("Score", String(format: "%.1f", item.score)),
            ("Requested video", request.videoId),
        ]
        if !item.reasons.isEmpty {
            ranking.append(("Match reasons", item.reasons.joined(separator: " · ")))
        }
        out.append(("Best Match", ranking))

        return out
    }

    private var plainText: String {
        sections.map { sec in
            ([sec.title] + sec.rows.map { "  \($0.label): \($0.value)" }).joined(separator: "\n")
        }.joined(separator: "\n\n")
    }

    var body: some View {
        NavigationStack {
            List {
                ForEach(sections, id: \.title) { section in
                    Section(section.title) {
                        ForEach(Array(section.rows.enumerated()), id: \.offset) { _, row in
                            VStack(alignment: .leading, spacing: 3) {
                                Text(row.label)
                                    .font(.polar(.caption, weight: .semibold))
                                    .foregroundStyle(.secondary)
                                Text(row.value)
                                    .font(.polar(.subheadline))
                                    .foregroundStyle(.primary)
                                    .textSelection(.enabled)
                            }
                            .padding(.vertical, 2)
                            .polarGroupedRow()
                        }
                    }
                }
            }
            .polarGroupedList()
            .navigationTitle("Source Info")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button {
                        UIPasteboard.general.string = plainText
                        PolarHaptics.success()
                        copied = true
                        Task {
                            try? await Task.sleep(for: .seconds(2))
                            copied = false
                        }
                    } label: {
                        Label(copied ? "Copied" : "Copy Details", systemImage: copied ? "checkmark" : "doc.on.doc")
                            .foregroundStyle(PolarColors.ink)
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents([.medium, .large])
    }
}
