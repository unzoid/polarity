import PolarKit
import SwiftUI
import UIKit

/// Backwards-compatible alias keeping callers working while presenting Polarity's
/// full-screen frosted-glass `SourcesOverlayView`.
typealias SourcePickerView = SourcesOverlayView

/// Polarity's signature frosted-glass cardless Sources overlay (`src/phone/SourcesOverlay.tsx`):
/// sleek monochrome translucent capsule filter pills at top, cardless 3-column source rows with
/// `SourceFilterState` micro-badges, live stream readiness probes, redacted source inspection sheet,
/// portrait floating close button, and compact landscape layout that maximizes visible rows.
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
    @Environment(\.verticalSizeClass) private var verticalSizeClass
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
    @State private var downloadOfflineReady: OfflineDownload?
    @State private var readinessByURL: [String: StreamReadiness] = [:]
    @State private var probingURLs: Set<String> = []
    @State private var savedSourceURL: String?
    @State private var inspectedItem: InspectedSource?
    @State private var loadTask: Task<Void, Never>?
    @State private var readinessTask: Task<Void, Never>?
    @State private var loadGeneration: UInt64 = 0
    @State private var readinessGeneration: UInt64 = 0
    @State private var hasPlayedFromOverlay = false
    @State private var deferredOpenSettings = false
    @State private var blockedByViewingLimit = false

    private struct InspectedSource: Identifiable {
        let id: String
        let item: ScoredSourceItem
        let isDownloaded: Bool
    }

    private struct IndexedSourceRow: Identifiable {
        let id: String
        let item: ScoredSourceItem
        let showLeadingHairline: Bool
    }

    private static let sizeLabelRegex = try! NSRegularExpression(
        pattern: #"(\d+(?:\.\d+)?)\s*(GB|MB|GiB|MiB)"#,
        options: .caseInsensitive
    )

    private var isCompactHeight: Bool {
        verticalSizeClass == .compact
    }

    private var contentMaxWidth: CGFloat {
        isCompactHeight ? 680 : 460
    }

    private var backdropTint: Color {
        colorScheme == .light ? Color(white: 0.96).opacity(0.80) : Color.black.opacity(0.86)
    }

    private var rawSources: [ScoredSourceItem] { response?.sources ?? [] }

    /// When Settings → Anime → Hide 4K Upscale Sources is on, hides 2160p anime releases while non-4K sources exist.
    private func visibleSources(from sources: [ScoredSourceItem], hideAnime4k: Bool) -> [ScoredSourceItem] {
        guard request.isAnime && hideAnime4k else { return sources }
        let non4k = sources.filter { $0.quality.resolution != 2160 }
        return non4k.isEmpty ? sources : non4k
    }

    private var allSources: [ScoredSourceItem] {
        visibleSources(from: rawSources, hideAnime4k: hideAnime4k)
    }

    private var anime4kHiddenCount: Int {
        max(0, rawSources.count - allSources.count)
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

    private func makeRows(_ items: [ScoredSourceItem], section: String) -> [IndexedSourceRow] {
        var seen: [String: Int] = [:]
        return items.enumerated().map { idx, item in
            let base = "\(section)|\(item.rankPosition)|\(item.source.addon)|\(item.source.url)"
            let occurrence = seen[base, default: 0]
            seen[base] = occurrence + 1
            let rowID = occurrence == 0 ? base : "\(base)#\(occurrence)"
            return IndexedSourceRow(id: rowID, item: item, showLeadingHairline: idx > 0)
        }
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
            // Full-screen blurred frosted glass backdrop adapting cleanly to Light & Dark mode
            Group {
                if reduceTransparency {
                    PolarColors.canvas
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
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)

            // Signature floating 58pt round Close / Done button in portrait; landscape places Close / Done
            // in the compact header bar so 4–5+ source rows stay visible simultaneously.
            if !isCompactHeight {
                VStack {
                    Spacer()
                    Button {
                        PolarHaptics.selection()
                        if subView != .list {
                            withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                                subView = .list
                            }
                        } else {
                            dismiss()
                        }
                    } label: {
                        Image(systemName: subView == .filters ? "checkmark" : "xmark")
                            .font(.polar(22, weight: .semibold, relativeTo: .title3))
                            .foregroundStyle(PolarColors.pillInk)
                            .frame(width: 58, height: 58)
                            .background(PolarColors.pillLight, in: Circle())
                            .shadow(color: Color.black.opacity(colorScheme == .light ? 0.18 : 0.40), radius: 14, y: 5)
                    }
                    .buttonStyle(.plain)
                    .padding(.bottom, 26)
                    .accessibilityLabel(
                        subView == .filters
                            ? L10n.Common.done
                            : subView == .addon
                                ? PolarL10n.string("apple_detail.backToSources", defaultValue: "Back to sources")
                                : L10n.Common.close
                    )
                }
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
                isSaved: savedSourceURL == inspected.item.source.url,
                isDownloaded: inspected.isDownloaded
            )
            .polarityPreferences(model.settings)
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
                    cancelInFlightTasks()
                    loading = false
                    response = nil
                    return
                }
            } else {
                blockedByViewingLimit = false
            }
            hideAnime4k = request.isAnime && animeNo4kPref
            loadSavedSourceURL()
            await performLoad(applyDefaultFilter: true)
        }
        .onChange(of: filter) { _, _ in
            guard !loading, response != nil else { return }
            startReadinessProbes(for: filteredSources, generation: loadGeneration)
        }
        .onChange(of: hideAnime4k) { _, _ in
            guard !loading, response != nil else { return }
            startReadinessProbes(for: filteredSources, generation: loadGeneration)
        }
        .onDisappear {
            cancelInFlightTasks()
            if deferredOpenSettings {
                deferredOpenSettings = false
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(350))
                    model.showingSettings = true
                }
            }
        }
    }

    private func cancelInFlightTasks() {
        loadTask?.cancel()
        loadTask = nil
        readinessTask?.cancel()
        readinessTask = nil
        probingURLs = []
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
        VStack(spacing: isCompactHeight ? 4 : 10) {
            listHeaderBar
                .frame(maxWidth: contentMaxWidth)

            if let response, !response.sources.isEmpty {
                filterControls
                    .frame(maxWidth: contentMaxWidth)
            }
        }
        .padding(.horizontal, isCompactHeight ? 16 : 20)
        .padding(.top, isCompactHeight ? 6 : 14)
        .padding(.bottom, isCompactHeight ? 4 : 6)

        if isCompactHeight {
            Rectangle()
                .fill(PolarColors.hairline)
                .frame(height: 0.75)
        }

        if blockedByViewingLimit {
            stateContainer {
                PolarEmptyState(
                    icon: "hand.raised.fill",
                    title: ViewingLimit.notice,
                    message: PolarL10n.string(
                        "apple_detail.viewingLimitRestrictedMessage",
                        defaultValue: "This title exceeds the active profile's viewing restrictions."
                    ),
                    compact: isCompactHeight,
                    actionTitle: L10n.Common.close,
                    actionIcon: "xmark",
                    action: { dismiss() }
                )
            }
        } else if loading && response == nil {
            loadingSkeletons
        } else if response == nil {
            stateContainer {
                PolarErrorState(
                    title: PolarL10n.string("apple_detail.sourcesUnavailableTitle", defaultValue: "Sources Unavailable"),
                    message: PolarL10n.string(
                        "apple_detail.sourcesUnavailableMessage",
                        defaultValue: "The media engine isn't ready yet. Try again in a moment."
                    ),
                    icon: "exclamationmark.triangle.fill",
                    retryTitle: PolarL10n.string("apple_detail.tryAgain", defaultValue: "Try Again"),
                    isRetrying: loading,
                    onRetry: { triggerReload(applyDefaultFilter: true) },
                    compact: isCompactHeight
                )
            }
        } else if let response, response.asked.isEmpty {
            stateContainer {
                PolarEmptyState(
                    icon: "puzzlepiece.extension",
                    title: PolarL10n.string("apple_detail.noStreamAddonsTitle", defaultValue: "No Stream Add-ons Installed"),
                    message: PolarL10n.string(
                        "apple_detail.noStreamAddonsMessage",
                        defaultValue: "Polarity is a media player. Connect a compatible stream add-on in Settings → Add-ons to load playable sources for this title."
                    ),
                    compact: isCompactHeight,
                    actionTitle: PolarL10n.string("apple_detail.manageAddons", defaultValue: "Manage Add-ons"),
                    actionIcon: "puzzlepiece.extension",
                    action: { requestOpenSettings() }
                )
            }
        } else if let response, response.sources.isEmpty {
            if response.hidden > 0 {
                stateContainer {
                    PolarEmptyState(
                        icon: "line.3.horizontal.decrease.circle",
                        title: PolarL10n.string("apple_detail.allSourcesFilteredTitle", defaultValue: "All Sources Filtered"),
                        message: PolarL10n.format(
                            "apple_detail.allSourcesFilteredMessage",
                            defaultValue: "All %1$lld sources are hidden by your settings in Settings → Sources.",
                            Int64(response.hidden)
                        ),
                        compact: isCompactHeight,
                        actionTitle: PolarL10n.string("apple_detail.sourceSettings", defaultValue: "Source Settings"),
                        actionIcon: "slider.horizontal.3",
                        action: { requestOpenSettings() },
                        secondaryTitle: PolarL10n.string("apple_detail.tryAgain", defaultValue: "Try Again"),
                        secondaryAction: { triggerReload(applyDefaultFilter: true) }
                    )
                }
            } else if !response.failed.isEmpty {
                stateContainer {
                    PolarErrorState(
                        title: PolarL10n.string("apple_detail.addonsDidntRespondTitle", defaultValue: "Add-ons Didn't Respond"),
                        message: PolarL10n.format(
                            "apple_detail.noResponseFromAddons",
                            defaultValue: "No response from %1$@.",
                            response.failed.joined(separator: ", ")
                        ),
                        icon: "wifi.exclamationmark",
                        retryTitle: PolarL10n.string("apple_detail.tryAgain", defaultValue: "Try Again"),
                        isRetrying: loading,
                        onRetry: { triggerReload(applyDefaultFilter: true) },
                        secondaryTitle: PolarL10n.string("apple_detail.manageAddons", defaultValue: "Manage Add-ons"),
                        secondaryAction: { requestOpenSettings() },
                        compact: isCompactHeight
                    )
                }
            } else {
                stateContainer {
                    PolarEmptyState(
                        icon: "film.stack",
                        title: PolarL10n.string("apple_detail.noSourcesFoundTitle", defaultValue: "No Sources Found"),
                        message: PolarL10n.string(
                            "apple_detail.noSourcesFoundMessage",
                            defaultValue: "Installed add-ons returned no playable streams for this video."
                        ),
                        compact: isCompactHeight,
                        actionTitle: PolarL10n.string("apple_detail.tryAgain", defaultValue: "Try Again"),
                        actionIcon: "arrow.clockwise",
                        action: { triggerReload(applyDefaultFilter: true) },
                        secondaryTitle: PolarL10n.string("apple_detail.manageAddons", defaultValue: "Manage Add-ons"),
                        secondaryAction: { requestOpenSettings() }
                    )
                }
            }
        } else if filteredSources.isEmpty {
            stateContainer {
                PolarEmptyState(
                    icon: "line.3.horizontal.decrease.circle",
                    title: PolarL10n.string("apple_detail.noMatchingSourcesTitle", defaultValue: "No Matching Sources"),
                    message: PolarL10n.format(
                        "apple_detail.noMatchingSourcesMessage",
                        defaultValue: "None of the %1$lld available sources match the active filters.",
                        Int64(allSources.count)
                    ),
                    compact: isCompactHeight,
                    actionTitle: PolarL10n.string("apple_detail.clearFilters", defaultValue: "Clear Filters"),
                    actionIcon: "xmark.circle",
                    action: { clearAllFilters() }
                )
            }
        } else {
            sourceRowsScrollView
        }
    }

    @ViewBuilder
    private var listHeaderBar: some View {
        let titleText = downloadOnly
            ? PolarL10n.string("apple_detail.downloadSource", defaultValue: "Download Source")
            : L10n.Player.sources
        let subtitleText = request.subtitle ?? request.card.name
        if isCompactHeight {
            HStack(spacing: 10) {
                headerCircleButton(systemName: "xmark", accessibilityLabel: L10n.Common.close) {
                    PolarHaptics.selection()
                    dismiss()
                }

                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(titleText)
                        .font(.polar(17, weight: .bold, relativeTo: .headline))
                        .tracking(-0.2)
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(1)
                    if !subtitleText.isEmpty {
                        Text("·")
                            .font(.polar(13, weight: .semibold, relativeTo: .footnote))
                            .foregroundStyle(PolarColors.inkTertiary)
                        Text(subtitleText)
                            .font(.polar(13, weight: .medium, relativeTo: .footnote))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(1)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)

                headerCircleButton(
                    systemName: "arrow.clockwise",
                    accessibilityLabel: PolarL10n.string("apple_detail.refreshSources", defaultValue: "Refresh sources"),
                    disabled: loading
                ) {
                    PolarHaptics.selection()
                    triggerReload(applyDefaultFilter: false)
                }
            }
        } else {
            ZStack {
                VStack(spacing: 4) {
                    Text(titleText)
                        .font(.polar(20, weight: .bold, relativeTo: .title3))
                        .tracking(-0.3)
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(1)

                    if !subtitleText.isEmpty {
                        Text(subtitleText)
                            .font(.polar(13, weight: .medium, relativeTo: .footnote))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(1)
                            .frame(maxWidth: 260)
                    }
                }

                HStack {
                    Spacer()
                    headerCircleButton(
                        systemName: "arrow.clockwise",
                        accessibilityLabel: PolarL10n.string("apple_detail.refreshSources", defaultValue: "Refresh sources"),
                        disabled: loading
                    ) {
                        PolarHaptics.selection()
                        triggerReload(applyDefaultFilter: false)
                    }
                }
            }
        }
    }

    private func headerCircleButton(
        systemName: String,
        accessibilityLabel: String,
        disabled: Bool = false,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.polar(14, weight: .semibold, relativeTo: .subheadline))
                .foregroundStyle(PolarColors.ink.opacity(disabled ? 0.35 : 0.85))
                .frame(width: 36, height: 36)
                .background(PolarColors.fill3, in: Circle())
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        .accessibilityLabel(accessibilityLabel)
    }

    private func clearAllFilters() {
        PolarHaptics.selection()
        withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
            var cleared = SourceFilterState()
            cleared.sort = configuredSort
            cleared.hideNonMatching = model.settings.sourceFiltersHide
            filter = cleared
            groupByAddon = false
        }
    }

    private func clearSecondaryFilters() {
        PolarHaptics.selection()
        withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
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

    @ViewBuilder
    private func stateContainer<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        ScrollView(showsIndicators: false) {
            VStack {
                if !isCompactHeight {
                    Spacer(minLength: 28)
                }
                content()
                Spacer(minLength: isCompactHeight ? 24 : 112)
            }
            .frame(maxWidth: .infinity)
            .padding(.top, isCompactHeight ? 8 : 20)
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
                    downloadStatusBanner(downloadMessage)
                }

                if matchedMain.isEmpty && !softOtherMain.isEmpty {
                    VStack(spacing: 10) {
                        Text(PolarL10n.string("apple_detail.noSourcesMatchEveryFilter", defaultValue: "No sources match every filter."))
                            .font(.polar(14, relativeTo: .subheadline))
                            .foregroundStyle(PolarColors.inkSecondary)
                        Button {
                            clearAllFilters()
                        } label: {
                            HStack(spacing: 6) {
                                Image(systemName: "xmark.circle")
                                    .font(.polar(13, weight: .semibold, relativeTo: .caption))
                                Text(PolarL10n.string("apple_detail.clearFilters", defaultValue: "Clear Filters"))
                            }
                            .font(.polar(13.5, weight: .semibold, relativeTo: .subheadline))
                            .foregroundStyle(PolarColors.ink)
                            .padding(.horizontal, 16)
                            .frame(height: 38)
                            .background(PolarColors.fill3, in: Capsule())
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                }

                if groupByAddon && !matchedMain.isEmpty {
                    let grouped = groupedByAddon(matchedMain)
                    ForEach(grouped, id: \.addon) { group in
                        sectionKicker("\(group.addon) · \(PolarL10n.shared.formatNumber(group.items.count))")
                        let rows = makeRows(group.items, section: "addon:\(group.addon)")
                        ForEach(rows) { row in
                            if row.showLeadingHairline { rowHairline }
                            sourceRow(row.item, featured: false)
                        }
                    }
                } else {
                    if let bestItem {
                        sectionKicker(PolarL10n.string("apple_detail.sourceSortBestMatch", defaultValue: "Best Match"))
                        sourceRow(bestItem, featured: true)
                    }

                    if !moreItems.isEmpty {
                        sectionKicker(
                            showBest
                                ? PolarL10n.string("apple_detail.moreSources", defaultValue: "More Sources")
                                : PolarL10n.string("apple_detail.allSources", defaultValue: "All Sources")
                        )
                        let rows = makeRows(moreItems, section: "main")
                        ForEach(rows) { row in
                            if row.showLeadingHairline { rowHairline }
                            sourceRow(row.item, featured: false)
                        }
                    }
                }

                if !softOtherMain.isEmpty {
                    sectionKicker(PolarL10n.string("apple_detail.otherSources", defaultValue: "Other Sources"))
                    let rows = makeRows(softOtherMain, section: "soft")
                    ForEach(rows) { row in
                        if row.showLeadingHairline { rowHairline }
                        sourceRow(row.item, featured: false)
                    }
                }

                if !otherEpRows.isEmpty {
                    sectionKicker(PolarL10n.string("apple_detail.otherEpisodes", defaultValue: "Other Episodes"))
                    let rows = makeRows(otherEpRows, section: "otherEp")
                    ForEach(rows) { row in
                        if row.showLeadingHairline { rowHairline }
                        sourceRow(row.item, featured: false)
                    }
                }

                if let response,
                   loading || !probingURLs.isEmpty || anime4kHiddenCount > 0 || response.hidden > 0 || !response.failed.isEmpty {
                    VStack(spacing: 6) {
                        if loading {
                            HStack(spacing: 8) {
                                ProgressView()
                                    .controlSize(.mini)
                                    .tint(PolarColors.inkSecondary)
                                Text(PolarL10n.string("apple_detail.refreshingSources", defaultValue: "Refreshing sources…"))
                                    .font(.polar(12.5, weight: .medium, relativeTo: .caption))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                        } else if !probingURLs.isEmpty {
                            HStack(spacing: 8) {
                                ProgressView()
                                    .controlSize(.mini)
                                    .tint(PolarColors.inkSecondary)
                                Text(PolarL10n.string("apple_detail.checkingStreamReadiness", defaultValue: "Checking stream readiness…"))
                                    .font(.polar(12.5, weight: .medium, relativeTo: .caption))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                        }
                        if anime4kHiddenCount > 0 {
                            Button {
                                PolarHaptics.selection()
                                withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                                    hideAnime4k = false
                                }
                            } label: {
                                Text(
                                    PolarL10n.format(
                                        "apple_detail.anime4kHiddenShow",
                                        defaultValue: "%1$lld 4K upscales hidden by Anime settings · Show",
                                        Int64(anime4kHiddenCount)
                                    )
                                )
                                    .font(.polar(12.5, weight: .semibold, relativeTo: .caption).monospacedDigit())
                                    .foregroundStyle(PolarColors.ink)
                                    .padding(.horizontal, 12)
                                    .frame(minHeight: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                        if response.hidden > 0 {
                            Text(
                                PolarL10n.format(
                                    "apple_detail.moreHiddenBySourceSettings",
                                    defaultValue: "%1$lld more hidden by Settings → Sources",
                                    Int64(response.hidden)
                                )
                            )
                                .font(.polar(12, weight: .medium, relativeTo: .caption).monospacedDigit())
                                .foregroundStyle(PolarColors.inkTertiary)
                        }
                        if !response.failed.isEmpty {
                            Label(
                                CoreDiagnostics.redact(
                                    PolarL10n.format(
                                        "apple_detail.noResponseFromAddonsCompact",
                                        defaultValue: "No response from %1$@",
                                        response.failed.joined(separator: ", ")
                                    )
                                ),
                                systemImage: "exclamationmark.circle"
                            )
                            .font(.polar(12, weight: .medium, relativeTo: .caption))
                            .foregroundStyle(PolarColors.inkTertiary)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.top, 16)
                }
            }
            .frame(maxWidth: contentMaxWidth)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, isCompactHeight ? 16 : 20)
            .padding(.top, isCompactHeight ? 4 : 10)
            .padding(.bottom, isCompactHeight ? 20 : 124)
        }
        .refreshable {
            await performLoad(applyDefaultFilter: false)
        }
        .sensoryFeedback(.selection, trigger: filter)
        .mask(
            LinearGradient(
                stops: isCompactHeight
                    ? [
                        .init(color: .black, location: 0.0),
                        .init(color: .black, location: 0.94),
                        .init(color: .clear, location: 1.0),
                    ]
                    : [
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

    private func downloadStatusBanner(_ message: String) -> some View {
        HStack(spacing: 8) {
            Image(systemName: downloadError ? "exclamationmark.triangle.fill" : "arrow.down.circle.fill")
                .foregroundStyle(downloadError ? PolarColors.warning : PolarColors.good)
            Text(message)
                .font(.polar(12.5, weight: .medium, relativeTo: .caption))
                .foregroundStyle(PolarColors.ink)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 4)
            if !downloadError, let offline = downloadOfflineReady {
                Button(PolarL10n.string("apple_detail.playOffline", defaultValue: "Play Offline")) {
                    PolarHaptics.impact(.light)
                    playOffline(offline)
                }
                .font(.polar(12.5, weight: .bold, relativeTo: .caption))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 8)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
                .buttonStyle(.plain)
            }
            if !downloadError {
                Button(PolarL10n.string("apple_detail.view", defaultValue: "View")) {
                    PolarHaptics.selection()
                    openDownloadsInLibrary()
                }
                .font(.polar(12.5, weight: .bold, relativeTo: .caption))
                .foregroundStyle(PolarColors.inkSecondary)
                .padding(.horizontal, 8)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 2)
        .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .padding(.top, 4)
        .padding(.bottom, 6)
    }

    private func groupedByAddon(_ items: [ScoredSourceItem]) -> [(addon: String, items: [ScoredSourceItem])] {
        var order: [String] = []
        var buckets: [String: [ScoredSourceItem]] = [:]
        for item in items {
            let key = item.source.addon.isEmpty
                ? PolarL10n.string("apple_detail.unknownAddon", defaultValue: "Unknown Add-on")
                : item.source.addon
            if buckets[key] == nil { order.append(key) }
            buckets[key, default: []].append(item)
        }
        return order.map { ($0, buckets[$0] ?? []) }
    }

    private func sourceRow(_ item: ScoredSourceItem, featured: Bool) -> some View {
        let dl = model.downloadForVideo(request.videoId)
        let isSameURL = dl?.url == item.source.url
        let isDownloaded = isSameURL && dl?.state == .done
        let isDownloading = isSameURL && (dl?.state == .downloading || dl?.state == .paused)
        let isPausedDownload = isSameURL && dl?.state == .paused
        let offlineForRow = isDownloaded ? dl : nil
        return CardlessSourceRow(
            item: item,
            featured: featured,
            isCurrent: item.source.url == currentSourceURL,
            isSaved: savedSourceURL == item.source.url && item.source.url != currentSourceURL,
            readiness: readinessByURL[item.source.url],
            isProbing: probingURLs.contains(item.source.url) && readinessByURL[item.source.url] == nil,
            runtimeSec: request.runtimeSec,
            downloadOnly: downloadOnly,
            isDownloaded: isDownloaded,
            isDownloading: isDownloading,
            isPausedDownload: isPausedDownload,
            showDownload: !downloadOnly && onSelectSource == nil,
            onPick: {
                if downloadOnly {
                    if let offlineForRow {
                        PolarHaptics.selection()
                        downloadError = false
                        downloadOfflineReady = offlineForRow
                        downloadMessage = PolarL10n.string(
                            "apple_detail.alreadyDownloadedMessage",
                            defaultValue: "Already downloaded — ready for offline playback."
                        )
                    } else if isDownloading {
                        PolarHaptics.selection()
                        downloadError = false
                        downloadOfflineReady = nil
                        downloadMessage = isPausedDownload
                            ? PolarL10n.string(
                                "apple_detail.downloadPausedMessage",
                                defaultValue: "Download paused — resume in Library → Downloads."
                            )
                            : PolarL10n.string(
                                "apple_detail.alreadyDownloadingMessage",
                                defaultValue: "Already downloading — check Library → Downloads."
                            )
                    } else {
                        startDownload(item.source)
                    }
                } else {
                    select(item.source)
                }
            },
            onDownload: {
                guard !isDownloaded && !isDownloading else { return }
                startDownload(item.source)
            },
            onPlayOffline: offlineForRow.map { offline in
                { playOffline(offline) }
            },
            onViewDownloads: {
                openDownloadsInLibrary()
            },
            onInspect: {
                inspectedItem = InspectedSource(
                    id: "\(item.rankPosition)|\(item.source.url)",
                    item: item,
                    isDownloaded: isDownloaded
                )
            }
        )
    }

    // MARK: Monochrome Capsule Filter Controls (Sleek HEAD style + compact landscape strip)

    @ViewBuilder
    private var filterControls: some View {
        let f = facets
        let showResolutions = f.resolutions.count > 1 || filter.resolution != .all
        let showAddon = f.addons.count > 1
        let active = activeChips

        if isCompactHeight {
            // Single sleek horizontal capsule strip in landscape so 4–5+ source rows remain visible.
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    if showResolutions {
                        resolutionPills(facets: f, equalWidth: false)
                        Rectangle()
                            .fill(PolarColors.hairlineStrong)
                            .frame(width: 1, height: 20)
                            .padding(.horizontal, 2)
                    }
                    if showAddon {
                        addonTriggerPill(expand: false)
                    }
                    filtersTriggerPill(expand: false)
                    if !active.isEmpty {
                        Rectangle()
                            .fill(PolarColors.hairlineStrong)
                            .frame(width: 1, height: 20)
                            .padding(.horizontal, 2)
                        activeFilterPills(active)
                    }
                }
            }
            .animation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion), value: filter)
        } else {
            VStack(spacing: 8) {
                if showResolutions {
                    HStack(spacing: 6) {
                        resolutionPills(facets: f, equalWidth: true)
                    }
                }

                HStack(spacing: 8) {
                    if showAddon {
                        addonTriggerPill(expand: true)
                    }
                    filtersTriggerPill(expand: true)
                }

                if !active.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            activeFilterPills(active)
                        }
                    }
                }
            }
            .animation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion), value: filter)
        }
    }

    @ViewBuilder
    private func resolutionPills(facets f: SourceFacets, equalWidth: Bool) -> some View {
        qualityPill(
            SourceFilterState.ResolutionFilter.all.localizedLabel,
            selected: filter.resolution == .all,
            equalWidth: equalWidth
        ) {
            filter.resolution = .all
        }
        ForEach(f.resolutions) { opt in
            let res = SourceFilterState.ResolutionFilter(rawValue: opt.key) ?? .all
            let isSelected = filter.resolution == res
            qualityPill(opt.label, selected: isSelected, dim: opt.count == 0, equalWidth: equalWidth) {
                filter.resolution = isSelected ? .all : res
            }
        }
    }

    private func qualityPill(
        _ label: String,
        selected: Bool,
        dim: Bool = false,
        equalWidth: Bool,
        action: @escaping () -> Void
    ) -> some View {
        Button {
            PolarHaptics.selection()
            withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                action()
            }
        } label: {
            Text(label)
                .font(.polar(isCompactHeight ? 13 : 14, weight: selected ? .bold : .semibold, relativeTo: .subheadline).monospacedDigit())
                .lineLimit(1)
                .minimumScaleFactor(0.85)
                .foregroundStyle(selected ? PolarColors.pillInk : PolarColors.ink.opacity(dim ? 0.38 : 0.78))
                .padding(.horizontal, equalWidth ? 4 : 13)
                .frame(maxWidth: equalWidth ? .infinity : nil)
                .frame(height: isCompactHeight ? 34 : 40)
                .background(selected ? PolarColors.pillLight : PolarColors.fill2, in: Capsule())
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func addonTriggerPill(expand: Bool) -> some View {
        let addonName = filter.addon
        let isSelected = addonName != nil
        return Button {
            PolarHaptics.selection()
            withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                subView = .addon
            }
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "puzzlepiece.extension")
                    .font(.polar(isCompactHeight ? 11.5 : 12.5, weight: .semibold, relativeTo: .caption))
                Text(addonName ?? PolarL10n.string("apple_detail.allAddons", defaultValue: "All add-ons"))
                    .lineLimit(1)
                if expand {
                    Spacer(minLength: 4)
                }
                Image(systemName: "chevron.down")
                    .font(.polar(10.5, weight: .bold, relativeTo: .caption2))
            }
            .font(.polar(isCompactHeight ? 13 : 14, weight: .semibold, relativeTo: .subheadline))
            .foregroundStyle(isSelected ? PolarColors.ink : PolarColors.inkSecondary)
            .padding(.horizontal, isCompactHeight ? 12 : 14)
            .frame(maxWidth: expand ? .infinity : nil)
            .frame(height: isCompactHeight ? 34 : 40)
            .background(isSelected ? PolarColors.fill4 : PolarColors.fill2, in: Capsule())
            .overlay(
                Capsule()
                    .strokeBorder(isSelected ? PolarColors.hairlineStrong : Color.clear, lineWidth: 0.75)
            )
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(
            isSelected
                ? PolarL10n.format("apple_detail.addonSelectedAccessibility", defaultValue: "Add-on: %1$@", addonName ?? "")
                : PolarL10n.string("apple_detail.allAddons", defaultValue: "All add-ons")
        )
    }

    private func filtersTriggerPill(expand: Bool) -> some View {
        let hasActive = activeSecondaryCount > 0
        return Button {
            PolarHaptics.selection()
            withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                subView = .filters
            }
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "line.3.horizontal.decrease")
                    .font(.polar(isCompactHeight ? 12 : 13, weight: .semibold, relativeTo: .caption))
                Text(PolarL10n.string("apple_detail.filters", defaultValue: "Filters"))
                    .lineLimit(1)
                if hasActive {
                    Text(PolarL10n.shared.formatNumber(activeSecondaryCount))
                        .font(.polar(11, weight: .bold, relativeTo: .caption2).monospacedDigit())
                        .foregroundStyle(PolarColors.pillInk)
                        .padding(.horizontal, 5.5)
                        .frame(height: 18)
                        .background(PolarColors.pillLight, in: Capsule())
                }
            }
            .font(.polar(isCompactHeight ? 13 : 14, weight: .semibold, relativeTo: .subheadline))
            .foregroundStyle(hasActive ? PolarColors.ink : PolarColors.inkSecondary)
            .padding(.horizontal, isCompactHeight ? 12 : 14)
            .frame(maxWidth: expand ? .infinity : nil)
            .frame(height: isCompactHeight ? 34 : 40)
            .background(hasActive ? PolarColors.fill4 : PolarColors.fill2, in: Capsule())
            .overlay(
                Capsule()
                    .strokeBorder(hasActive ? PolarColors.hairlineStrong : Color.clear, lineWidth: 0.75)
            )
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(
            hasActive
                ? PolarL10n.format("apple_detail.filtersActiveAccessibility", defaultValue: "Filters, %1$lld on", Int64(activeSecondaryCount))
                : PolarL10n.string("apple_detail.filters", defaultValue: "Filters")
        )
    }

    @ViewBuilder
    private func activeFilterPills(_ active: [ActiveChip]) -> some View {
        ForEach(active, id: \.key) { chip in
            Button {
                PolarHaptics.selection()
                withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                    chip.clear()
                }
            } label: {
                HStack(spacing: 5) {
                    Text(chip.label)
                        .lineLimit(1)
                    Image(systemName: "xmark")
                        .font(.polar(9, weight: .heavy, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                .font(.polar(12.5, weight: .semibold, relativeTo: .caption))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 12)
                .frame(height: 34)
                .background(PolarColors.fill3, in: Capsule())
                .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(
                PolarL10n.format("apple_detail.removeFilterAccessibility", defaultValue: "Remove filter %1$@", chip.label)
            )
        }
        if active.count >= 2 {
            Button(L10n.Common.clear) {
                clearSecondaryFilters()
            }
            .font(.polar(12.5, weight: .semibold, relativeTo: .caption))
            .foregroundStyle(PolarColors.inkSecondary)
            .padding(.horizontal, 10)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
            .buttonStyle(.plain)
        }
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
            out.append(ActiveChip(key: "size", label: size.localizedLabel) { filter.size = nil })
        }
        for (key, label) in SourceFilterState.tagLabels where filter.tags.contains(key) {
            out.append(ActiveChip(key: "tag:\(key)", label: label) { filter.tags.remove(key) })
        }
        if filter.exactEpisode {
            out.append(
                ActiveChip(
                    key: "exact",
                    label: PolarL10n.string("apple_detail.thisEpisodeOnly", defaultValue: "This episode only")
                ) { filter.exactEpisode = false }
            )
        }
        if groupByAddon {
            out.append(
                ActiveChip(
                    key: "group",
                    label: PolarL10n.string("apple_detail.groupedByAddon", defaultValue: "Grouped by add-on")
                ) { groupByAddon = false }
            )
        }
        if filter.sort != configuredSort {
            out.append(ActiveChip(key: "sort", label: filter.sort.localizedLabel) { filter.sort = configuredSort })
        }
        return out
    }

    // MARK: Add-on Sub-View

    private var addonPickerContent: some View {
        VStack(spacing: 0) {
            if isCompactHeight {
                HStack(spacing: 10) {
                    headerCircleButton(
                        systemName: "chevron.backward",
                        accessibilityLabel: PolarL10n.string("apple_detail.backToSources", defaultValue: "Back to sources")
                    ) {
                        PolarHaptics.selection()
                        withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                            subView = .list
                        }
                    }
                    Text(PolarL10n.string("apple_detail.addon", defaultValue: "Add-on"))
                        .font(.polar(17, weight: .bold, relativeTo: .headline))
                        .foregroundStyle(PolarColors.ink)
                        .frame(maxWidth: .infinity)
                    Color.clear
                        .frame(width: 44, height: 44)
                }
                .frame(maxWidth: contentMaxWidth)
                .padding(.horizontal, 16)
                .padding(.top, 6)
                .padding(.bottom, 6)

                Rectangle()
                    .fill(PolarColors.hairline)
                    .frame(height: 0.75)
            } else {
                Text(PolarL10n.string("apple_detail.addon", defaultValue: "Add-on"))
                    .font(.polar(20, weight: .bold, relativeTo: .title3))
                    .foregroundStyle(PolarColors.ink)
                    .padding(.top, 22)
                    .padding(.bottom, 16)
            }

            ScrollView(showsIndicators: false) {
                VStack(spacing: 6) {
                    addonOptionButton(
                        label: PolarL10n.string("apple_detail.allAddons", defaultValue: "All add-ons"),
                        count: allSources.count,
                        selected: filter.addon == nil
                    ) {
                        PolarHaptics.selection()
                        filter.addon = nil
                        withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                            subView = .list
                        }
                    }
                    ForEach(facets.addons) { item in
                        addonOptionButton(
                            label: item.label.isEmpty
                                ? PolarL10n.string("apple_detail.unknownAddon", defaultValue: "Unknown Add-on")
                                : item.label,
                            count: item.count,
                            selected: filter.addon == item.key
                        ) {
                            PolarHaptics.selection()
                            filter.addon = filter.addon == item.key ? nil : item.key
                            withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                                subView = .list
                            }
                        }
                    }
                }
                .frame(maxWidth: contentMaxWidth)
                .frame(maxWidth: .infinity)
                .padding(.top, isCompactHeight ? 12 : 24)
                .padding(.bottom, isCompactHeight ? 24 : 130)
            }
        }
    }

    private func addonOptionButton(label: String, count: Int?, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                if selected {
                    Image(systemName: "checkmark")
                        .font(.polar(14, weight: .bold, relativeTo: .subheadline))
                        .foregroundStyle(PolarColors.ink)
                }
                Text(label)
                    .font(.polar(selected ? 21 : 18, weight: selected ? .bold : .medium, relativeTo: .title3))
                    .foregroundStyle(selected ? PolarColors.ink : PolarColors.inkSecondary)
                    .lineLimit(1)
                if let count {
                    Text(PolarL10n.shared.formatNumber(count))
                        .font(.polar(selected ? 14 : 13, weight: .medium, relativeTo: .footnote).monospacedDigit())
                        .foregroundStyle(selected ? PolarColors.inkSecondary : PolarColors.inkTertiary)
                }
            }
            .padding(.vertical, 10)
            .padding(.horizontal, 24)
            .frame(minHeight: 48)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    // MARK: Filters Sub-View

    private var filtersPickerContent: some View {
        let f = facets
        let matchedCount = filter.hideNonMatching ? filteredSources.count : filteredSources.filter { filter.matches($0) }.count
        return VStack(spacing: 0) {
            if isCompactHeight {
                HStack(spacing: 10) {
                    if activeSecondaryCount > 0 {
                        Button(L10n.Common.reset) {
                            clearSecondaryFilters()
                        }
                        .font(.polar(14.5, weight: .semibold, relativeTo: .subheadline))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .frame(minWidth: 44, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                        .buttonStyle(.plain)
                    } else {
                        headerCircleButton(
                            systemName: "chevron.backward",
                            accessibilityLabel: PolarL10n.string("apple_detail.backToSources", defaultValue: "Back to sources")
                        ) {
                            PolarHaptics.selection()
                            withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                                subView = .list
                            }
                        }
                    }

                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(PolarL10n.string("apple_detail.filters", defaultValue: "Filters"))
                            .font(.polar(17, weight: .bold, relativeTo: .headline))
                            .foregroundStyle(PolarColors.ink)
                        Text("·")
                            .font(.polar(13, weight: .semibold, relativeTo: .footnote))
                            .foregroundStyle(PolarColors.inkTertiary)
                        Text(
                            PolarL10n.format(
                                "apple_detail.matchingCountCompact",
                                defaultValue: "%1$lld matching",
                                Int64(matchedCount)
                            )
                        )
                            .font(.polar(13, weight: .medium, relativeTo: .footnote).monospacedDigit())
                            .foregroundStyle(PolarColors.inkSecondary)
                            .contentTransition(.numericText())
                    }
                    .frame(maxWidth: .infinity)

                    Button(L10n.Common.done) {
                        PolarHaptics.selection()
                        withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                            subView = .list
                        }
                    }
                    .font(.polar(14.5, weight: .bold, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.ink)
                    .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                    .contentShape(Rectangle())
                    .buttonStyle(.plain)
                }
                .frame(maxWidth: contentMaxWidth)
                .padding(.horizontal, 16)
                .padding(.top, 6)
                .padding(.bottom, 6)

                Rectangle()
                    .fill(PolarColors.hairline)
                    .frame(height: 0.75)
            } else {
                ZStack {
                    VStack(spacing: 4) {
                        Text(PolarL10n.string("apple_detail.filters", defaultValue: "Filters"))
                            .font(.polar(20, weight: .bold, relativeTo: .title3))
                            .foregroundStyle(PolarColors.ink)
                        Text(
                            PolarL10n.format(
                                "apple_detail.matchingSourcesCount",
                                defaultValue: "%1$lld matching sources",
                                Int64(matchedCount)
                            )
                        )
                            .font(.polar(13, weight: .medium, relativeTo: .footnote).monospacedDigit())
                            .foregroundStyle(PolarColors.inkSecondary)
                            .contentTransition(.numericText())
                    }
                    if activeSecondaryCount > 0 {
                        HStack {
                            Spacer()
                            Button(L10n.Common.reset) {
                                clearSecondaryFilters()
                            }
                            .font(.polar(14.5, weight: .semibold, relativeTo: .subheadline))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                            .contentShape(Rectangle())
                            .buttonStyle(.plain)
                        }
                    }
                }
                .frame(maxWidth: contentMaxWidth)
                .padding(.horizontal, 20)
                .padding(.top, 20)
                .padding(.bottom, 14)
            }

            ScrollView(showsIndicators: false) {
                VStack(alignment: .leading, spacing: isCompactHeight ? 16 : 22) {
                    filterSection(
                        sectionKey: "sort",
                        label: PolarL10n.string("apple_detail.sort", defaultValue: "Sort"),
                        options: SourceFilterState.Sort.allCases.map { ($0.rawValue, $0.localizedLabel, nil as Int?) },
                        isOn: { filter.sort.rawValue == $0 }
                    ) { key in
                        filter.sort = SourceFilterState.Sort(rawValue: key) ?? configuredSort
                    }

                    if f.addons.count > 1 {
                        filterSection(
                            sectionKey: "grouping",
                            label: PolarL10n.string("apple_detail.sourceGrouping", defaultValue: "Grouping"),
                            options: [
                                ("flat", PolarL10n.string("apple_detail.sourceGroupingCombined", defaultValue: "Combined list"), nil),
                                ("addon", PolarL10n.string("apple_detail.sourceGroupingByAddon", defaultValue: "Group by add-on"), nil),
                            ],
                            isOn: { ($0 == "addon") == groupByAddon }
                        ) { key in
                            groupByAddon = (key == "addon")
                        }
                    }

                    if f.languages.count > 1 {
                        filterSection(
                            sectionKey: "audio",
                            label: L10n.Player.audio,
                            options: [("", PolarL10n.string("apple_detail.filterAny", defaultValue: "Any"), nil)]
                                + f.languages.map { ($0.key, $0.label, $0.count) },
                            isOn: { ($0.isEmpty && filter.language == nil) || filter.language == $0 }
                        ) { key in
                            filter.language = key.isEmpty || filter.language == key ? nil : key
                        }
                    }

                    if f.origins.count > 1 {
                        filterSection(
                            sectionKey: "origin",
                            label: PolarL10n.string("apple_detail.sourceOrigin", defaultValue: "Source"),
                            options: [("", PolarL10n.string("apple_detail.filterAny", defaultValue: "Any"), nil)]
                                + f.origins.map { ($0.key, $0.label, $0.count) },
                            isOn: { ($0.isEmpty && filter.origin == nil) || filter.origin == $0 }
                        ) { key in
                            filter.origin = key.isEmpty || filter.origin == key ? nil : key
                        }
                    }

                    if f.maxGB > 2 {
                        let presets = SourceFilterState.sizePresets.filter { $0.low < f.maxGB }
                        filterSection(
                            sectionKey: "size",
                            label: PolarL10n.string("apple_detail.sourceSize", defaultValue: "Size"),
                            options: [("", PolarL10n.string("apple_detail.sourceAnySize", defaultValue: "Any size"), nil)]
                                + presets.map { ($0.label, $0.localizedLabel, nil) },
                            isOn: { ($0.isEmpty && filter.size == nil) || filter.size?.label == $0 }
                        ) { key in
                            let preset = presets.first { $0.label == key }
                            filter.size = preset == nil || filter.size == preset ? nil : preset
                        }
                    }

                    if !f.tags.isEmpty {
                        filterSection(
                            sectionKey: "features",
                            label: PolarL10n.string("apple_detail.sourceFeatures", defaultValue: "Features"),
                            options: f.tags.map { ($0.key, $0.label, filter.tags.contains($0.key) ? nil : $0.count) },
                            isOn: { filter.tags.contains($0) }
                        ) { key in
                            if filter.tags.contains(key) { filter.tags.remove(key) } else { filter.tags.insert(key) }
                        }
                    }

                    if allSources.contains(where: { $0.source.otherEpisode }) {
                        filterSection(
                            sectionKey: "episode",
                            label: PolarL10n.string("apple_detail.episode", defaultValue: "Episode"),
                            options: [("exact", PolarL10n.string("apple_detail.thisEpisodeOnly", defaultValue: "This episode only"), nil)],
                            isOn: { _ in filter.exactEpisode }
                        ) { _ in
                            filter.exactEpisode.toggle()
                        }
                    }

                    if let hidden = response?.hidden, hidden > 0 {
                        Text(
                            PolarL10n.format(
                                "apple_detail.moreHiddenBySourceSettings",
                                defaultValue: "%1$lld more hidden by Settings → Sources",
                                Int64(hidden)
                            )
                        )
                            .font(.polar(12, weight: .medium, relativeTo: .caption).monospacedDigit())
                            .foregroundStyle(PolarColors.inkTertiary)
                    }
                }
                .frame(maxWidth: contentMaxWidth, alignment: .leading)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, isCompactHeight ? 16 : 20)
                .padding(.top, 10)
                .padding(.bottom, isCompactHeight ? 24 : 130)
            }
        }
    }

    /// A section of monochrome capsule chips, folded behind "Show all" past eight (`FILTER_FOLD`), with chosen ones always shown.
    private func filterSection(
        sectionKey: String,
        label: String,
        options: [(key: String, label: String, count: Int?)],
        isOn: @escaping (String) -> Bool,
        pick: @escaping (String) -> Void
    ) -> some View {
        let fold = 8
        let expanded = expandedSections.contains(sectionKey)
        let shown = expanded || options.count <= fold + 1
            ? options
            : options.enumerated().filter { $0.offset < fold || isOn($0.element.key) }.map(\.element)
        return VStack(alignment: .leading, spacing: 8) {
            sectionKicker(label, topPadding: 4)
            FlowLayout(spacing: 8) {
                ForEach(shown, id: \.key) { opt in
                    filterPill(opt.label, count: opt.count, active: isOn(opt.key)) {
                        pick(opt.key)
                    }
                }
                if options.count > fold + 1 {
                    Button(
                        expanded
                            ? L10n.Common.showLess
                            : PolarL10n.format("apple_detail.showAllCount", defaultValue: "Show all %1$lld", Int64(options.count))
                    ) {
                        PolarHaptics.selection()
                        withAnimation(PolarMotion.adaptive(PolarMotion.ui, reduced: reduceMotion)) {
                            if expanded { expandedSections.remove(sectionKey) } else { expandedSections.insert(sectionKey) }
                        }
                    }
                    .font(.polar(13, weight: .semibold, relativeTo: .subheadline).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
                    .padding(.horizontal, 10)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private func filterPill(_ label: String, count: Int? = nil, active: Bool, action: @escaping () -> Void) -> some View {
        Button {
            PolarHaptics.selection()
            withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                action()
            }
        } label: {
            HStack(spacing: 5) {
                Text(label)
                    .lineLimit(1)
                if let count {
                    Text(PolarL10n.shared.formatNumber(count))
                        .font(.polar(12, weight: .medium, relativeTo: .caption).monospacedDigit())
                        .foregroundStyle(active ? PolarColors.pillInk.opacity(0.6) : PolarColors.inkTertiary)
                }
            }
            .font(.polar(isCompactHeight ? 13 : 14, weight: active ? .bold : .semibold, relativeTo: .subheadline))
            .foregroundStyle(active ? PolarColors.pillInk : PolarColors.ink.opacity(count == 0 ? 0.38 : 0.85))
            .padding(.horizontal, 14)
            .frame(height: isCompactHeight ? 36 : 40)
            .background(active ? PolarColors.pillLight : PolarColors.fill2, in: Capsule())
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    // MARK: Skeletons & Helpers

    private var loadingSkeletons: some View {
        ScrollView(showsIndicators: false) {
            VStack(spacing: 0) {
                ForEach(0..<5, id: \.self) { i in
                    HStack(spacing: 12) {
                        PolarSkeleton(cornerRadius: 9)
                            .frame(width: 18, height: 18)
                        VStack(alignment: .leading, spacing: 7) {
                            PolarSkeleton(cornerRadius: 7)
                                .frame(width: i == 0 ? 170 : 130, height: i == 0 ? 16 : 14)
                            PolarSkeleton(cornerRadius: 5)
                                .frame(width: i == 0 ? 240 : 200, height: 11)
                        }
                        Spacer()
                        PolarSkeleton(cornerRadius: 6)
                            .frame(width: 48, height: 13)
                    }
                    .frame(minHeight: 60)
                    .padding(.horizontal, isCompactHeight ? 16 : 20)
                }

                if !enabledStreamAddons.isEmpty {
                    let addonList = enabledStreamAddons.prefix(3).joined(separator: ", ")
                    let askingText = enabledStreamAddons.count > 3
                        ? PolarL10n.format(
                            "apple_detail.askingAddonsAndMore",
                            defaultValue: "Asking %1$@ + %2$lld more…",
                            addonList,
                            Int64(enabledStreamAddons.count - 3)
                        )
                        : PolarL10n.format(
                            "apple_detail.askingAddons",
                            defaultValue: "Asking %1$@…",
                            addonList
                        )
                    HStack(spacing: 8) {
                        ProgressView()
                            .controlSize(.small)
                            .tint(PolarColors.inkSecondary)
                        Text(askingText)
                            .font(.polar(13, weight: .medium, relativeTo: .footnote))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(1)
                    }
                    .padding(.top, 16)
                    .padding(.horizontal, 20)
                }
            }
            .frame(maxWidth: contentMaxWidth)
            .frame(maxWidth: .infinity)
            .padding(.top, isCompactHeight ? 8 : 16)
            .padding(.bottom, isCompactHeight ? 24 : 124)
        }
    }

    private func sectionKicker(_ title: String, topPadding: CGFloat = 16) -> some View {
        let isArabic = PolarL10n.isArabicScriptActive
        return Text(isArabic ? title : title.uppercased())
            .font(.polar(11, weight: .semibold, relativeTo: .caption2).monospacedDigit())
            .tracking(isArabic ? 0 : 0.9)
            .foregroundStyle(PolarColors.inkTertiary)
            .padding(.top, isCompactHeight ? min(topPadding, 10) : topPadding)
            .padding(.bottom, 6)
    }

    private var rowHairline: some View {
        Rectangle()
            .fill(PolarColors.hairline)
            .frame(height: 0.75)
            .padding(.leading, 28)
    }

    // MARK: Actions & Lifecycle

    private func effectiveResumePosition() -> Double {
        let savedResume = model.progressForVideo(metaId: request.card.id, videoId: request.videoId)
        if savedResume > 0 {
            return savedResume
        } else if hasPlayedFromOverlay {
            return 0
        } else {
            return request.resumeAt
        }
    }

    private func select(_ source: Source) {
        guard !blockedByViewingLimit else { return }
        PolarHaptics.impact(.light)
        if let onSelectSource {
            onSelectSource(source)
            dismiss()
        } else {
            let effectiveResumeAt = effectiveResumePosition()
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
                isAnime: request.isAnime,
                runtimeSec: request.runtimeSec
            )
        }
    }

    private func playOffline(_ download: OfflineDownload) {
        guard !blockedByViewingLimit else { return }
        PolarHaptics.impact(.light)
        let playback = download.asPlaybackRequest(
            resumeAt: effectiveResumePosition(),
            episodes: request.episodes,
            isAnime: request.isAnime,
            runtimeSec: request.runtimeSec
        )
        if let onSelectSource {
            onSelectSource(playback.source)
            dismiss()
        } else {
            hasPlayedFromOverlay = true
            activePlayback = playback
        }
    }

    private func openDownloadsInLibrary() {
        model.pendingLibrarySection = "Downloads"
        model.selectedTab = .library
        dismiss()
    }

    private func startDownload(_ source: Source) {
        do {
            _ = try model.startDownload(source: source, request: request)
            PolarHaptics.success()
            downloadError = false
            downloadOfflineReady = nil
            downloadMessage = PolarL10n.string(
                "apple_detail.startedDownloadMessage",
                defaultValue: "Started download — check Library → Downloads."
            )
        } catch {
            downloadError = true
            downloadOfflineReady = nil
            downloadMessage = CoreDiagnostics.redact(error.localizedDescription)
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

    private func triggerReload(applyDefaultFilter: Bool) {
        loadTask?.cancel()
        readinessTask?.cancel()
        readinessTask = nil
        probingURLs = []
        loadTask = Task { @MainActor in
            await loadSources(applyDefaultFilter: applyDefaultFilter)
        }
    }

    private func performLoad(applyDefaultFilter: Bool) async {
        loadTask?.cancel()
        readinessTask?.cancel()
        readinessTask = nil
        probingURLs = []
        let task = Task { @MainActor in
            await loadSources(applyDefaultFilter: applyDefaultFilter)
        }
        loadTask = task
        await withTaskCancellationHandler {
            await task.value
        } onCancel: {
            task.cancel()
        }
    }

    private func loadSources(applyDefaultFilter: Bool) async {
        loadGeneration &+= 1
        let generation = loadGeneration
        guard let client = model.client else {
            loading = false
            return
        }
        let hadNoSources = response?.sources.isEmpty ?? true
        loading = true
        readinessTask?.cancel()
        readinessTask = nil
        readinessByURL = [:]
        probingURLs = []

        // Always pass `animeNo4k: false` so Rust does not strip 4K anime streams before Swift's
        // `hideAnime4k` setting + "Show" toggle can control visibility (#18 P0.1).
        let result = await client.sourcesForOptions(
            kind: request.card.kind,
            videoId: request.videoId,
            device: model.currentDeviceCapabilities(),
            runtimeSec: request.runtimeSec,
            connectionMbps: nil,
            isAnime: request.isAnime,
            animeNo4k: false
        )
        guard !Task.isCancelled, generation == loadGeneration else { return }

        let visible = visibleSources(from: result.sources, hideAnime4k: hideAnime4k)
        let nextFilter = (applyDefaultFilter || hadNoSources)
            ? makeDefaultFilter(for: visible)
            : filter

        // Commit response, computed default filter, and `loading = false` together so there is no
        // 1-frame unfiltered flash (#18 P1.8).
        response = result
        filter = nextFilter
        loading = false

        let filtered = nextFilter.apply(to: visible)
        startReadinessProbes(for: filtered, generation: generation)
    }

    /// Probes readiness concurrently for the top 6 unprobed *filtered* candidates (`READY_CHECKS`).
    private func startReadinessProbes(for candidates: [ScoredSourceItem], generation: UInt64) {
        guard let client = model.client else { return }
        var seen = Set<String>()
        var topSix: [ScoredSourceItem] = []
        for item in candidates where !item.source.otherEpisode {
            let url = item.source.url
            guard !url.isEmpty, seen.insert(url).inserted else { continue }
            topSix.append(item)
            if topSix.count == 6 { break }
        }
        let toProbe = topSix.filter { readinessByURL[$0.source.url] == nil }
        guard !toProbe.isEmpty else {
            if !probingURLs.isEmpty {
                readinessTask?.cancel()
                readinessTask = nil
                probingURLs = []
            }
            return
        }
        let nextProbeSet = Set(toProbe.map(\.source.url))
        if nextProbeSet == probingURLs && readinessTask != nil {
            return
        }

        readinessTask?.cancel()
        readinessGeneration &+= 1
        let probeGen = readinessGeneration
        let probedURLs = toProbe.map(\.source.url)
        probingURLs = nextProbeSet

        readinessTask = Task {
            await withTaskGroup(of: (String, StreamReadiness).self) { group in
                for item in toProbe {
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
                        probingURLs.remove(url)
                    }
                }
            }
            await MainActor.run {
                guard generation == loadGeneration, probeGen == readinessGeneration else { return }
                probingURLs.subtract(probedURLs)
            }
        }
    }

    static func parseSizeLabel(_ source: Source) -> String? {
        let combined = "\(source.label) \(source.text)"
        let nsRange = NSRange(combined.startIndex..., in: combined)
        guard let match = sizeLabelRegex.firstMatch(in: combined, range: nsRange),
              let range = Range(match.range, in: combined) else {
            return nil
        }
        return String(combined[range])
            .replacingOccurrences(of: "GiB", with: "GB")
            .replacingOccurrences(of: "MiB", with: "MB")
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
/// `[lead icon] [title + crisp outlined micro-badges + detail + match reason] [size/bitrate + download]`.
private struct CardlessSourceRow: View {
    let item: ScoredSourceItem
    let featured: Bool
    let isCurrent: Bool
    let isSaved: Bool
    let readiness: StreamReadiness?
    let isProbing: Bool
    let runtimeSec: Double?
    let downloadOnly: Bool
    let isDownloaded: Bool
    let isDownloading: Bool
    let isPausedDownload: Bool
    let showDownload: Bool
    let onPick: () -> Void
    let onDownload: () -> Void
    let onPlayOffline: (() -> Void)?
    let onViewDownloads: () -> Void
    let onInspect: () -> Void

    /// Resolution title and ordered `SourceBadge`s from `SourceFilterState.badges` (#34).
    private var titleText: String {
        switch item.quality.resolution {
        case 2160: return "4K"
        case .some(let r): return "\(r)p"
        case .none:
            if item.source.label.isEmpty { return item.source.addon }
            return item.source.label.components(separatedBy: " · ").first ?? item.source.label
        }
    }

    private var badges: [SourceBadge] {
        SourceFilterState.badges(for: item.quality, isSaved: isSaved, maxCount: 5)
    }

    private var sizeText: String? {
        if let bytes = item.quality.sizeBytes, bytes > 0 {
            let gb = Double(bytes) / 1e9
            return gb >= 1
                ? String(format: gb >= 10 ? "%.0f GB" : "%.1f GB", gb)
                : String(format: "%.0f MB", Double(bytes) / 1e6)
        }
        return SourcesOverlayView.parseSizeLabel(item.source)
    }

    private var estimatedBitrateText: String? {
        guard let bytes = item.quality.sizeBytes, bytes > 0,
              let runtime = runtimeSec, runtime > 0 else { return nil }
        let mbps = (Double(bytes) * 8.0) / (runtime * 1_000_000.0)
        guard mbps >= 0.1 && mbps <= 500 else { return nil }
        return mbps >= 10 ? String(format: "%.0f Mbps", mbps) : String(format: "%.1f Mbps", mbps)
    }

    private var readinessLabel: String? {
        switch readiness {
        case .ready: return nil
        case .slow: return PolarL10n.string("apple_detail.readinessMayBuffer", defaultValue: "May buffer")
        case .notReady: return PolarL10n.string("apple_detail.unavailable", defaultValue: "Unavailable")
        case .unchecked, .none: return nil
        }
    }

    var body: some View {
        let sizeText = self.sizeText
        let bitrateText = self.estimatedBitrateText
        let rowBadges = self.badges
        let isNotReady = readiness == .notReady
        let isReady = readiness == .ready
        let isSlow = readiness == .slow
        let detailText: String = {
            var parts: [String] = []
            if isCurrent {
                parts.append(PolarL10n.string("apple_detail.sourcePlaying", defaultValue: "Playing"))
            } else if let readinessLabel {
                parts.append(readinessLabel)
            }
            if isDownloaded {
                parts.append(PolarL10n.string("apple_detail.downloaded", defaultValue: "Downloaded"))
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
                                .font(.polar(13, weight: .bold, relativeTo: .footnote))
                                .foregroundStyle(PolarColors.ink)
                        } else if isProbing {
                            ProgressView()
                                .controlSize(.mini)
                                .tint(PolarColors.inkSecondary)
                        } else if isNotReady {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.polar(12, relativeTo: .footnote))
                                .foregroundStyle(PolarColors.warning)
                        } else if isSlow {
                            Image(systemName: "exclamationmark.circle")
                                .font(.polar(12.5, weight: .semibold, relativeTo: .footnote))
                                .foregroundStyle(PolarColors.warning)
                        } else if isReady {
                            Image(systemName: "bolt.fill")
                                .font(.polar(13, relativeTo: .footnote))
                                .foregroundStyle(PolarColors.good)
                        } else if featured {
                            Image(systemName: "bolt.fill")
                                .font(.polar(13, relativeTo: .footnote))
                                .foregroundStyle(PolarColors.ink)
                        } else if downloadOnly {
                            Image(systemName: isDownloaded ? "arrow.down.circle.fill" : "arrow.down.to.line")
                                .font(.polar(13, weight: .semibold, relativeTo: .footnote))
                                .foregroundStyle(isDownloaded ? PolarColors.good : PolarColors.inkSecondary)
                        } else {
                            Color.clear
                        }
                    }
                    .frame(width: 18)
                    .accessibilityHidden(true)

                    // Center text + crisp outlined micro-badges (wraps cleanly on narrow screens / AX Dynamic Type)
                    VStack(alignment: .leading, spacing: 4) {
                        FlowLayout(spacing: 6) {
                            Text(titleText)
                                .font(.polar(featured ? 17 : 16, weight: (featured || isCurrent) ? .bold : .semibold, relativeTo: .headline).monospacedDigit())
                                .tracking(-0.2)
                                .foregroundStyle(featured || isCurrent ? PolarColors.ink : PolarColors.ink.opacity(isNotReady ? 0.5 : 0.9))
                                .lineLimit(1)
                                .fixedSize()

                            ForEach(rowBadges) { badge in
                                Text(badge.label)
                                    .font(.polar(10.5, weight: .semibold, relativeTo: .caption2).monospacedDigit())
                                    .tracking(0.2)
                                    .foregroundStyle(
                                        badge.isWarning ? PolarColors.danger
                                            : badge.isHighlighted ? PolarColors.ink
                                            : PolarColors.inkSecondary
                                    )
                                    .lineLimit(1)
                                    .fixedSize()
                                    .padding(.horizontal, 5)
                                    .frame(height: 18)
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                                            .strokeBorder(
                                                badge.isWarning ? PolarColors.danger.opacity(0.5)
                                                    : badge.isHighlighted ? PolarColors.hairlineStrong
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
                                .font(.polar(13, weight: .medium, relativeTo: .footnote).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                        }

                        if featured && !item.reasons.isEmpty {
                            Text(item.reasons.prefix(3).joined(separator: " · "))
                                .polarText(.caption)
                                .foregroundStyle(PolarColors.inkTertiary)
                                .lineLimit(1)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .layoutPriority(1)

                    if sizeText != nil || bitrateText != nil {
                        VStack(alignment: .trailing, spacing: 2) {
                            if let sizeText {
                                Text(sizeText)
                                    .font(.polar(13.5, weight: .semibold, relativeTo: .footnote).monospacedDigit())
                                    .foregroundStyle(featured ? PolarColors.ink : PolarColors.inkSecondary)
                                    .fixedSize()
                            }
                            if let bitrateText {
                                Text(bitrateText)
                                    .font(.polar(11, weight: .medium, relativeTo: .caption2).monospacedDigit())
                                    .foregroundStyle(PolarColors.inkTertiary)
                                    .fixedSize()
                            }
                        }
                    }
                }
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if showDownload || isDownloaded {
                downloadAccessory
            }
        }
        .opacity(isNotReady ? 0.62 : 1)
        .padding(.vertical, featured ? 12 : 10)
        .contextMenu {
            if let onPlayOffline, isDownloaded {
                Button(action: onPlayOffline) {
                    Label(PolarL10n.string("apple_detail.playOffline", defaultValue: "Play Offline"), systemImage: "play.fill")
                }
                if !downloadOnly {
                    Button(action: onPick) {
                        Label(
                            PolarL10n.string("apple_detail.playStream", defaultValue: "Play Stream"),
                            systemImage: "antenna.radiowaves.left.and.right"
                        )
                    }
                }
                Button(action: onViewDownloads) {
                    Label(
                        PolarL10n.string("apple_detail.viewInDownloads", defaultValue: "View in Downloads"),
                        systemImage: "arrow.down.circle"
                    )
                }
            } else {
                if !(downloadOnly && isDownloading) {
                    Button(action: onPick) {
                        Label(
                            downloadOnly
                                ? PolarL10n.string("apple_detail.downloadThisSource", defaultValue: "Download This Source")
                                : PolarL10n.string("apple_detail.playThisSource", defaultValue: "Play This Source"),
                            systemImage: downloadOnly ? "arrow.down.to.line" : "play.fill"
                        )
                    }
                }
                if showDownload && !isDownloading {
                    Button(action: onDownload) {
                        Label(
                            PolarL10n.string("apple_detail.downloadSource", defaultValue: "Download Source"),
                            systemImage: "arrow.down.to.line"
                        )
                    }
                } else if isDownloading {
                    Button(action: onViewDownloads) {
                        Label(
                            PolarL10n.string("apple_detail.viewInDownloads", defaultValue: "View in Downloads"),
                            systemImage: "arrow.down.circle"
                        )
                    }
                }
            }
            Button(action: onInspect) {
                Label(PolarL10n.string("apple_detail.sourceInfo", defaultValue: "Source Info"), systemImage: "info.circle")
            }
        }
    }

    @ViewBuilder
    private var downloadAccessory: some View {
        if isDownloaded {
            Menu {
                if let onPlayOffline {
                    Button(action: onPlayOffline) {
                        Label(PolarL10n.string("apple_detail.playOffline", defaultValue: "Play Offline"), systemImage: "play.fill")
                    }
                }
                Button(action: onInspect) {
                    Label(PolarL10n.string("apple_detail.sourceInfo", defaultValue: "Source Info"), systemImage: "info.circle")
                }
                Button(action: onViewDownloads) {
                    Label(
                        PolarL10n.string("apple_detail.viewInDownloads", defaultValue: "View in Downloads"),
                        systemImage: "arrow.down.circle"
                    )
                }
            } label: {
                Image(systemName: "arrow.down.circle.fill")
                    .font(.polar(16, weight: .semibold, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.good)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(PolarL10n.string("apple_detail.downloadedOptionsAccessibility", defaultValue: "Downloaded, options"))
        } else if isDownloading {
            Menu {
                Button(action: onViewDownloads) {
                    Label(
                        PolarL10n.string("apple_detail.viewInDownloads", defaultValue: "View in Downloads"),
                        systemImage: "arrow.down.circle"
                    )
                }
                Button(action: onInspect) {
                    Label(PolarL10n.string("apple_detail.sourceInfo", defaultValue: "Source Info"), systemImage: "info.circle")
                }
            } label: {
                Image(systemName: isPausedDownload ? "pause.circle" : "arrow.down.circle")
                    .font(.polar(16, weight: .semibold, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(
                isPausedDownload
                    ? PolarL10n.string("apple_detail.downloadPausedOptionsAccessibility", defaultValue: "Download paused, options")
                    : PolarL10n.string("apple_detail.downloadingOptionsAccessibility", defaultValue: "Downloading, options")
            )
        } else {
            Button(action: onDownload) {
                Image(systemName: "arrow.down.to.line")
                    .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(PolarL10n.string("apple_detail.downloadSource", defaultValue: "Download Source"))
        }
    }
}

// MARK: - Source Info Sheet (uses PolarKit.SourceRedactor)

/// Inspectable details sheet for a source row (long-press → Source Info), strictly masked via `PolarKit.SourceRedactor`.
private struct SourceInfoSheet: View {
    let item: ScoredSourceItem
    let request: SourceSheetRequest
    let filter: SourceFilterState
    let readiness: StreamReadiness?
    let isSaved: Bool
    var isDownloaded: Bool = false

    @Environment(\.dismiss) private var dismiss
    @State private var copied = false
    @State private var copyResetTask: Task<Void, Never>?

    private struct InfoRow: Identifiable {
        let id: String
        let label: String
        let value: String
    }

    private struct InfoSection: Identifiable {
        let id: String
        let title: String
        let rows: [InfoRow]
    }

    private var sections: [InfoSection] {
        let s = item.source
        let q = item.quality
        var out: [InfoSection] = []

        func makeSection(_ title: String, entries: [(String, String)]) -> InfoSection {
            var seen: [String: Int] = [:]
            let rows = entries.map { label, value in
                let count = seen[label, default: 0]
                seen[label] = count + 1
                let rowID = count == 0 ? "\(title)|\(label)" : "\(title)|\(label)#\(count)"
                return InfoRow(id: rowID, label: label, value: value)
            }
            return InfoSection(id: title, title: title, rows: rows)
        }

        var fromAddon: [(String, String)] = []
        if !s.addon.isEmpty {
            fromAddon.append((PolarL10n.string("apple_detail.addon", defaultValue: "Add-on"), s.addon))
        }
        if !s.label.isEmpty {
            fromAddon.append((PolarL10n.string("apple_detail.sourceInfoLabel", defaultValue: "Label"), SourceRedactor.maskText(s.label)))
        }
        if !s.text.isEmpty {
            fromAddon.append((PolarL10n.string("apple_detail.sourceInfoDescription", defaultValue: "Description"), SourceRedactor.maskText(s.text)))
        }
        fromAddon.append(("URL", SourceRedactor.maskURL(s.url)))
        for h in s.headers {
            fromAddon.append((
                PolarL10n.format("apple_detail.sourceInfoRequestHeader", defaultValue: "Request header %1$@", SourceRedactor.maskText(h.name)),
                SourceRedactor.mask
            ))
        }
        out.append(makeSection(PolarL10n.string("apple_detail.sourceInfoFromAddon", defaultValue: "From the Add-on"), entries: fromAddon))

        var parsed: [(String, String)] = []
        if let res = q.resolution {
            parsed.append((PolarL10n.string("apple_detail.sourceInfoResolution", defaultValue: "Resolution"), res == 2160 ? "4K (2160p)" : "\(res)p"))
        }
        let hdrText: String? = q.dolbyVision && q.hdr10Plus ? "Dolby Vision · HDR10+"
            : q.dolbyVision ? "Dolby Vision"
            : q.hdr10Plus ? "HDR10+"
            : q.hdr ? "HDR" : nil
        if let hdrText { parsed.append(("HDR", hdrText)) }
        if let codec = q.codec, !codec.isEmpty {
            parsed.append((PolarL10n.string("apple_detail.sourceInfoCodec", defaultValue: "Codec"), codec))
        }
        if let bytes = q.sizeBytes, bytes > 0 {
            let gb = Double(bytes) / 1e9
            parsed.append((
                PolarL10n.string("apple_detail.sourceSize", defaultValue: "Size"),
                gb >= 1 ? String(format: "%.2f GB", gb) : String(format: "%.0f MB", Double(bytes) / 1e6)
            ))
            if let runtime = request.runtimeSec, runtime > 0 {
                let mbps = (Double(bytes) * 8.0) / (runtime * 1_000_000.0)
                if mbps >= 0.1 && mbps <= 500 {
                    parsed.append((PolarL10n.string("apple_detail.sourceInfoEstBitrate", defaultValue: "Est. bitrate"), String(format: "%.1f Mbps", mbps)))
                }
            }
        }
        if !q.languages.isEmpty {
            parsed.append((
                PolarL10n.string("apple_detail.sourceInfoAudioLanguages", defaultValue: "Audio languages"),
                q.languages.map(SourceFilterState.languageLabel).joined(separator: ", ")
            ))
        }
        if !q.tags.isEmpty {
            parsed.append((PolarL10n.string("apple_detail.tags", defaultValue: "Tags"), q.tags.joined(separator: ", ")))
        }
        if let origin = q.source, !origin.isEmpty {
            parsed.append((PolarL10n.string("apple_detail.sourceInfoReleaseOrigin", defaultValue: "Release origin"), origin))
        }
        if q.lowQualitySource {
            parsed.append((
                PolarL10n.string("apple_detail.sourceInfoCam", defaultValue: "CAM / Telesync"),
                PolarL10n.string("apple_detail.sourceInfoCamValue", defaultValue: "Yes, never auto-picked")
            ))
        }
        if s.otherEpisode {
            parsed.append((
                PolarL10n.string("apple_detail.sourceInfoAnotherEpisode", defaultValue: "Another episode"),
                PolarL10n.string("apple_detail.sourceInfoAnotherEpisodeValue", defaultValue: "Yes, listed last")
            ))
        }
        if isDownloaded {
            parsed.append((
                PolarL10n.string("apple_detail.sourceInfoOffline", defaultValue: "Offline"),
                PolarL10n.string("apple_detail.sourceInfoOfflineValue", defaultValue: "Downloaded and ready for offline playback")
            ))
        }
        if isSaved {
            parsed.append((
                PolarL10n.string("apple_detail.sourceLastPlayed", defaultValue: "Last Played"),
                PolarL10n.string("apple_detail.sourceInfoLastPlayedValue", defaultValue: "Last played source for this video")
            ))
        }
        if let readiness {
            let label = switch readiness {
            case .ready: PolarL10n.string("apple_detail.readinessReadyInstant", defaultValue: "Ready (instant)")
            case .slow: PolarL10n.string("apple_detail.readinessSlowResponse", defaultValue: "Slow response (may buffer)")
            case .notReady: PolarL10n.string("apple_detail.unavailable", defaultValue: "Unavailable")
            case .unchecked: PolarL10n.string("apple_detail.readinessUnchecked", defaultValue: "Unchecked")
            }
            parsed.append((PolarL10n.string("apple_detail.sourceInfoReadiness", defaultValue: "Readiness"), label))
        }
        out.append(makeSection(PolarL10n.string("apple_detail.sourceInfoWhatPolarityRead", defaultValue: "What Polarity Read"), entries: parsed))

        var ranking: [(String, String)] = [
            (PolarL10n.string("apple_detail.sourceInfoRank", defaultValue: "Rank"), "#\(item.rankPosition)"),
            (PolarL10n.string("apple_detail.sourceInfoScore", defaultValue: "Score"), String(format: "%.1f", item.score)),
            (PolarL10n.string("apple_detail.sourceInfoRequestedVideo", defaultValue: "Requested video"), request.videoId),
        ]
        if !item.reasons.isEmpty {
            ranking.append((PolarL10n.string("apple_detail.sourceInfoMatchReasons", defaultValue: "Match reasons"), item.reasons.joined(separator: " · ")))
        }
        out.append(makeSection(PolarL10n.string("apple_detail.sourceSortBestMatch", defaultValue: "Best Match"), entries: ranking))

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
                ForEach(sections) { section in
                    Section {
                        ForEach(section.rows) { row in
                            VStack(alignment: .leading, spacing: 3) {
                                Text(row.label)
                                    .polarText(.caption)
                                    .foregroundStyle(PolarColors.inkSecondary)
                                Text(row.value)
                                    .font(.polar(.subheadline).monospacedDigit())
                                    .foregroundStyle(PolarColors.ink)
                                    .textSelection(.enabled)
                            }
                            .padding(.vertical, 2)
                            .polarGroupedRow()
                        }
                    } header: {
                        PolarGroupedSectionHeader(section.title)
                    }
                }
            }
            .polarGroupedList()
            .navigationTitle(PolarL10n.string("apple_detail.sourceInfo", defaultValue: "Source Info"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button {
                        UIPasteboard.general.string = plainText
                        PolarHaptics.success()
                        copied = true
                        copyResetTask?.cancel()
                        copyResetTask = Task { @MainActor in
                            try? await Task.sleep(for: .seconds(2))
                            guard !Task.isCancelled else { return }
                            copied = false
                        }
                    } label: {
                        Label(
                            copied ? L10n.Common.copied : PolarL10n.string("apple_detail.copyDetails", defaultValue: "Copy Details"),
                            systemImage: copied ? "checkmark" : "doc.on.doc"
                        )
                            .foregroundStyle(PolarColors.ink)
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button(L10n.Common.done) { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
        .onDisappear {
            copyResetTask?.cancel()
            copyResetTask = nil
        }
    }
}
