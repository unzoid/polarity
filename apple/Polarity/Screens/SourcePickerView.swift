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
    var currentSourceKey: String? = nil
    /// Optional pre-captured progress snapshot (used by in-player switching so live saves don't overwrite "Last used").
    var progressSnapshot: [Resume]? = nil
    /// When `true`, tapping a source starts an offline download instead of opening the player.
    var downloadOnly: Bool = false
    var onSelectSource: ((Source) -> Void)? = nil
    /// Invoked instead of mutating `model.showingSettings` during cover dismissal (`APPLE-9`).
    var onRequestSettings: (() -> Void)? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarToast) private var polarToast
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.colorScheme) private var colorScheme

    @State private var subView: OverlaySubView = .list
    @State private var response: ScoredSourcesResponse?
    @State private var loading = true
    @State private var filter: SourceFilterState
    @State private var hideAnime4k: Bool
    @State private var groupByAddon = false
    @State private var expandedSections: Set<String> = []
    @State private var activePlayback: PlaybackSessionRequest?
    @State private var downloadMessage: String?
    @State private var downloadError = false
    @State private var downloadOfflineReady: OfflineDownload?
    @State private var pendingOverwriteSource: Source?
    @State private var readinessByURL: [String: StreamReadiness] = [:]
    @State private var probingURLs: Set<String> = []
    @State private var progressEntries: [Resume] = []
    @State private var inspectedItem: InspectedSource?
    @State private var loadTask: Task<Void, Never>?
    @State private var readinessTask: Task<Void, Never>?
    @State private var progressTask: Task<Void, Never>?
    @State private var loadGeneration: UInt64 = 0
    @State private var readinessGeneration: UInt64 = 0
    @State private var hasPlayedFromOverlay = false
    @State private var deferredOpenSettings = false
    @State private var blockedByViewingLimit = false
    @State private var derived = SourcesDerivedCache()
    @State private var readinessBuffer = ReadinessBatchBuffer()

    init(
        request: SourceSheetRequest,
        model: AppModel,
        currentSourceURL: String? = nil,
        currentSourceKey: String? = nil,
        progressSnapshot: [Resume]? = nil,
        downloadOnly: Bool = false,
        onSelectSource: ((Source) -> Void)? = nil,
        onRequestSettings: (() -> Void)? = nil
    ) {
        self.request = request
        self._model = Bindable(wrappedValue: model)
        self.currentSourceURL = currentSourceURL
        self.currentSourceKey = currentSourceKey
        self.progressSnapshot = progressSnapshot
        self.downloadOnly = downloadOnly
        self.onSelectSource = onSelectSource
        self.onRequestSettings = onRequestSettings
        var initialFilter = SourceFilterState()
        initialFilter.sort = SourceFilterState.sort(fromSetting: model.settings.sourceSort)
        initialFilter.hideNonMatching = model.settings.sourceFiltersHide
        self._filter = State(initialValue: initialFilter)
        self._hideAnime4k = State(initialValue: request.isAnime && model.settings.animeNo4k)
    }

    @MainActor private static var deferredSettingsTask: Task<Void, Never>?
    @MainActor private static var deferredSettingsGeneration: UInt64 = 0

    private struct SourcesDerivedKey: Equatable {
        let generation: UInt64
        let hasResponse: Bool
        let filter: SourceFilterState
        let hideAnime4k: Bool
    }

    private struct SourcesDerivedCache {
        var key: SourcesDerivedKey?
        var allSources: [ScoredSourceItem] = []
        var anime4kHiddenCount: Int = 0
        var facets: SourceFacets = SourceFacets(items: [], filter: SourceFilterState())
        var filteredSources: [ScoredSourceItem] = []
        var matchedMain: [ScoredSourceItem] = []
        var softOtherMain: [ScoredSourceItem] = []
        var otherEpRows: [ScoredSourceItem] = []
        var hasOtherEpisodes: Bool = false
        var matchedCount: Int = 0
    }

    @MainActor
    private final class ReadinessBatchBuffer {
        private var pending: [String: StreamReadiness] = [:]
        private var flushTask: Task<Void, Never>?

        func enqueue(
            url: String,
            status: StreamReadiness,
            flush: @escaping @MainActor ([String: StreamReadiness]) -> Void
        ) {
            pending[url] = status
            guard flushTask == nil else { return }
            flushTask = Task { @MainActor [weak self] in
                try? await Task.sleep(for: .milliseconds(90))
                guard !Task.isCancelled, let self else { return }
                let batch = self.pending
                self.pending.removeAll(keepingCapacity: true)
                self.flushTask = nil
                if !batch.isEmpty {
                    flush(batch)
                }
            }
        }

        func flushNow(flush: @MainActor ([String: StreamReadiness]) -> Void) {
            flushTask?.cancel()
            flushTask = nil
            guard !pending.isEmpty else { return }
            let batch = pending
            pending.removeAll(keepingCapacity: true)
            flush(batch)
        }

        func cancel() {
            flushTask?.cancel()
            flushTask = nil
            pending.removeAll(keepingCapacity: false)
        }
    }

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

    private var edgeFadeBaseColor: Color {
        if reduceTransparency {
            return PolarColors.canvas
        }
        return colorScheme == .light ? Color(white: 0.96) : Color.black
    }

    private var rawSources: [ScoredSourceItem] { response?.sources ?? [] }

    /// When Settings → Anime → Hide 4K Upscale Sources is on, hides 2160p anime releases while non-4K sources exist.
    private func visibleSources(from sources: [ScoredSourceItem], hideAnime4k: Bool) -> [ScoredSourceItem] {
        guard request.isAnime && hideAnime4k else { return sources }
        let non4k = sources.filter { $0.quality.resolution != 2160 }
        return non4k.isEmpty ? sources : non4k
    }

    private var allSources: [ScoredSourceItem] { derived.allSources }
    private var anime4kHiddenCount: Int { derived.anime4kHiddenCount }
    private var facets: SourceFacets { derived.facets }
    private var filteredSources: [ScoredSourceItem] { derived.filteredSources }

    private func buildDerivedSources(
        response: ScoredSourcesResponse?,
        generation: UInt64,
        filter: SourceFilterState,
        hideAnime4k: Bool
    ) -> SourcesDerivedCache {
        let key = SourcesDerivedKey(
            generation: generation,
            hasResponse: response != nil,
            filter: filter,
            hideAnime4k: hideAnime4k
        )
        guard let response else {
            return SourcesDerivedCache(key: key)
        }
        let raw = response.sources
        let visible = visibleSources(from: raw, hideAnime4k: hideAnime4k)
        let filtered = filter.apply(to: visible)
        let facets = SourceFacets(items: visible, filter: filter)
        var nonOtherEp: [ScoredSourceItem] = []
        var otherEpRows: [ScoredSourceItem] = []
        nonOtherEp.reserveCapacity(filtered.count)
        for item in filtered {
            if item.source.otherEpisode {
                otherEpRows.append(item)
            } else {
                nonOtherEp.append(item)
            }
        }
        let matchedMain: [ScoredSourceItem]
        let softOtherMain: [ScoredSourceItem]
        if filter.hideNonMatching {
            matchedMain = nonOtherEp
            softOtherMain = []
        } else {
            var matched: [ScoredSourceItem] = []
            var soft: [ScoredSourceItem] = []
            matched.reserveCapacity(nonOtherEp.count)
            for item in nonOtherEp {
                if filter.matches(item) {
                    matched.append(item)
                } else {
                    soft.append(item)
                }
            }
            matchedMain = matched
            softOtherMain = soft
        }
        let matchedCount = matchedMain.count

        return SourcesDerivedCache(
            key: key,
            allSources: visible,
            anime4kHiddenCount: max(0, raw.count - visible.count),
            facets: facets,
            filteredSources: filtered,
            matchedMain: matchedMain,
            softOtherMain: softOtherMain,
            otherEpRows: otherEpRows,
            hasOtherEpisodes: visible.contains { $0.source.otherEpisode },
            matchedCount: matchedCount
        )
    }

    private func syncDerivedSources(
        response: ScoredSourcesResponse?,
        generation: UInt64,
        filter: SourceFilterState,
        hideAnime4k: Bool
    ) {
        let nextKey = SourcesDerivedKey(
            generation: generation,
            hasResponse: response != nil,
            filter: filter,
            hideAnime4k: hideAnime4k
        )
        guard derived.key != nextKey else { return }
        derived = buildDerivedSources(
            response: response,
            generation: generation,
            filter: filter,
            hideAnime4k: hideAnime4k
        )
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
        SourceFilterState.defaultFilter(for: items, settings: model.settings, isAnime: request.isAnime)
    }

    private var effectiveCurrentKey: String? {
        if let currentSourceKey, !currentSourceKey.isEmpty { return currentSourceKey }
        if let currentSourceURL, !currentSourceURL.isEmpty { return currentSourceURL }
        return nil
    }

    private func isCurrentSource(_ source: Source) -> Bool {
        guard let cur = effectiveCurrentKey else { return false }
        return SourceIdentity.key(for: source) == cur || source.url == cur
    }

    private var effectiveProgress: [Resume] {
        progressSnapshot ?? progressEntries
    }

    private var resolvedLastUsed: LastUsedMatch? {
        LastUsedResolver.resolve(
            progress: effectiveProgress,
            metaId: request.card.id,
            videoId: request.videoId,
            items: derived.matchedMain + derived.softOtherMain,
            isSeries: request.card.kind == "series"
        )
    }

    private func canLiftLastUsed(_ item: ScoredSourceItem) -> Bool {
        if readinessByURL[item.source.url] == .notReady { return false }
        if downloadOnly && !Self.isDownloadableURL(item.source.url) { return false }
        return true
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

            // Signature floating 58pt round Close / Done button in portrait over a smooth bottom fade veil
            // so scrolling rows never visually clash behind the button; landscape places Close / Done
            // in the compact header bar so 4–5+ source rows stay visible simultaneously.
            if !isCompactHeight {
                VStack(spacing: 0) {
                    Spacer()
                    LinearGradient(
                        stops: [
                            .init(color: edgeFadeBaseColor.opacity(0), location: 0.0),
                            .init(color: edgeFadeBaseColor.opacity(0.62), location: 0.36),
                            .init(color: edgeFadeBaseColor.opacity(0.92), location: 0.68),
                            .init(color: edgeFadeBaseColor.opacity(0.98), location: 1.0),
                        ],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                    .frame(height: 152)
                }
                .ignoresSafeArea(edges: .bottom)
                .allowsHitTesting(false)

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
            loadProgressEntries()
        }) { playback in
            PlayerView(request: playback, model: model)
                .polarPreferences(model.appearancePreferences)
                .environment(\.polarToast, polarToast)
        }
        .sheet(item: $inspectedItem) { inspected in
            let activeLastUsed = resolvedLastUsed
            let inspectedLastUsed: LastUsedMatch? = {
                guard let activeLastUsed,
                      !inspected.item.source.otherEpisode,
                      SourceIdentity.key(for: inspected.item.source) == activeLastUsed.key
                else { return nil }
                return activeLastUsed
            }()
            SourceInfoSheet(
                item: inspected.item,
                request: request,
                filter: filter,
                readiness: readinessByURL[inspected.item.source.url],
                lastUsed: inspectedLastUsed,
                isDownloaded: inspected.isDownloaded
            )
            .polarityPreferences(model.settings)
            .environment(\.polarToast, polarToast)
            .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .alert(
            PolarL10n.string("apple_detail.replaceDownloadTitle", defaultValue: "Replace Existing Download?"),
            isPresented: Binding(
                get: { pendingOverwriteSource != nil },
                set: { if !$0 { pendingOverwriteSource = nil } }
            ),
            presenting: pendingOverwriteSource
        ) { source in
            Button(PolarL10n.string("apple_detail.replaceDownloadAction", defaultValue: "Replace"), role: .destructive) {
                pendingOverwriteSource = nil
                startDownload(source)
            }
            Button(L10n.Common.cancel, role: .cancel) {
                pendingOverwriteSource = nil
            }
        } message: { _ in
            Text(
                PolarL10n.string(
                    "apple_detail.replaceDownloadMessage",
                    defaultValue: "This video is already downloaded offline. Starting a new download will replace the saved file."
                )
            )
        }
        .task(id: "\(request.id)|\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)|\(model.addonsRevision)") {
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
                    derived = SourcesDerivedCache()
                    return
                }
            } else {
                blockedByViewingLimit = false
            }
            hideAnime4k = request.isAnime && model.settings.animeNo4k
            async let progressLoadTask: Void = loadProgressEntriesAsync()
            await performLoad(applyDefaultFilter: true)
            await progressLoadTask
        }
        .onAppear {
            Self.deferredSettingsTask?.cancel()
            Self.deferredSettingsTask = nil
        }
        .onChange(of: model.settings.animeNo4k) { _, newValue in
            hideAnime4k = request.isAnime && newValue
        }
        .onChange(of: model.settings.sourceFiltersHide) { _, newValue in
            if filter.hideNonMatching != newValue {
                filter.hideNonMatching = newValue
            }
        }
        .onChange(of: filter) { _, newFilter in
            syncDerivedSources(response: response, generation: loadGeneration, filter: newFilter, hideAnime4k: hideAnime4k)
            guard !loading, response != nil else { return }
            startReadinessProbes(for: derived.filteredSources, generation: loadGeneration)
        }
        .onChange(of: hideAnime4k) { _, newHide in
            syncDerivedSources(response: response, generation: loadGeneration, filter: filter, hideAnime4k: newHide)
            guard !loading, response != nil else { return }
            startReadinessProbes(for: derived.filteredSources, generation: loadGeneration)
        }
        .onDisappear {
            cancelInFlightTasks()
            if deferredOpenSettings {
                deferredOpenSettings = false
                let capturedTab = model.selectedTab
                let capturedProfile = model.accountStatus.activeProfileId
                let capturedDrawerOpenCount = drawer?.openCount ?? 0
                let capturedModel = model
                let capturedDrawer = drawer
                Self.deferredSettingsTask?.cancel()
                Self.deferredSettingsGeneration &+= 1
                let gen = Self.deferredSettingsGeneration
                Self.deferredSettingsTask = Task { @MainActor in
                    defer {
                        if Self.deferredSettingsGeneration == gen {
                            Self.deferredSettingsTask = nil
                        }
                    }
                    try? await Task.sleep(for: .milliseconds(350))
                    guard !Task.isCancelled, Self.deferredSettingsGeneration == gen else { return }
                    guard capturedModel.selectedTab == capturedTab,
                          capturedModel.accountStatus.activeProfileId == capturedProfile,
                          !capturedModel.showingSettings,
                          !capturedModel.showingProfileSwitcher,
                          !capturedModel.showingSignIn,
                          !capturedModel.showingWatchParty,
                          (capturedDrawer?.openCount ?? 0) == capturedDrawerOpenCount else {
                        return
                    }
                    capturedModel.showingSettings = true
                }
            }
        }
    }

    private func cancelReadinessProbes() {
        readinessGeneration &+= 1
        readinessTask?.cancel()
        readinessTask = nil
        readinessBuffer.cancel()
        probingURLs = []
    }

    private func cancelInFlightTasks() {
        loadTask?.cancel()
        loadTask = nil
        progressTask?.cancel()
        progressTask = nil
        cancelReadinessProbes()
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

            if let downloadMessage {
                downloadStatusBanner(downloadMessage)
                    .frame(maxWidth: contentMaxWidth)
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .padding(.horizontal, isCompactHeight ? 16 : 20)
        .padding(.top, isCompactHeight ? 6 : 14)
        .padding(.bottom, isCompactHeight ? 4 : 6)
        .animation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion), value: downloadMessage)

        if isCompactHeight {
            Rectangle()
                .fill(PolarColors.hairline)
                .frame(height: 0.75)
        }

        let isInitialLoading = loading && response == nil
        Group {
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
                .transition(.opacity)
            } else if isInitialLoading {
                loadingSkeletons
                    .transition(.opacity)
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
                .transition(.opacity)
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
                .transition(.opacity)
            } else if let response, response.sources.isEmpty {
                Group {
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
                }
                .transition(.opacity)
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
                .transition(.opacity)
            } else {
                sourceRowsScrollView
                    .transition(.opacity)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: isInitialLoading)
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
                Spacer(minLength: isCompactHeight ? 24 : 124)
            }
            .frame(maxWidth: .infinity)
            .padding(.top, isCompactHeight ? 8 : 20)
        }
        .polarImmediateScrollTouches()
    }

    @ViewBuilder
    private var sourceRowsScrollView: some View {
        let matchedMain = derived.matchedMain
        let softOtherMain = derived.softOtherMain
        let otherEpRows = derived.otherEpRows
        let lastUsed = resolvedLastUsed
        let lastUsedKey = lastUsed?.key

        let showBest = !groupByAddon && filter.sort == .best && !matchedMain.isEmpty
        let bestPickIdx: Int? = {
            guard showBest else { return nil }
            return matchedMain.firstIndex(where: { readinessByURL[$0.source.url] != .notReady }) ?? 0
        }()
        let bestItem = bestPickIdx.map { matchedMain[$0] }
        let bestMatchesLastUsed = bestItem.map { SourceIdentity.key(for: $0.source) == lastUsedKey } ?? false
        let rawMoreItems: [ScoredSourceItem] = {
            guard let bestPickIdx else { return matchedMain }
            return matchedMain.enumerated().compactMap { $0.offset == bestPickIdx ? nil : $0.element }
        }()
        let moreItems: [ScoredSourceItem] = {
            guard showBest, !bestMatchesLastUsed else { return rawMoreItems }
            return LastUsedResolver.liftingFirst(rawMoreItems, matchingKey: lastUsedKey, canLift: canLiftLastUsed)
        }()
        let groupedAddonSections: [(addon: String, rows: [IndexedSourceRow])] = {
            guard groupByAddon && !matchedMain.isEmpty else { return [] }
            return groupedByAddon(matchedMain).map { group in
                let ordered = filter.sort == .best
                    ? LastUsedResolver.liftingFirst(group.items, matchingKey: lastUsedKey, canLift: canLiftLastUsed)
                    : group.items
                return (addon: group.addon, rows: makeRows(ordered, section: "addon:\(group.addon)"))
            }
        }()
        let moreRows = makeRows(moreItems, section: "main")
        let softRows = makeRows(softOtherMain, section: "soft")
        let markedRowID: String? = {
            guard let lastUsedKey, !bestMatchesLastUsed else { return nil }
            if groupByAddon {
                for section in groupedAddonSections {
                    if let hit = section.rows.first(where: { SourceIdentity.key(for: $0.item.source) == lastUsedKey }) {
                        return hit.id
                    }
                }
            } else if let hit = moreRows.first(where: { SourceIdentity.key(for: $0.item.source) == lastUsedKey }) {
                return hit.id
            }
            return softRows.first(where: { SourceIdentity.key(for: $0.item.source) == lastUsedKey })?.id
        }()

        ScrollView(showsIndicators: false) {
            LazyVStack(alignment: .leading, spacing: 0) {
                if matchedMain.isEmpty && (!softOtherMain.isEmpty || !otherEpRows.isEmpty) {
                    let noticeText = !softOtherMain.isEmpty
                        ? PolarL10n.string("apple_detail.noSourcesMatchEveryFilter", defaultValue: "No sources match every filter.")
                        : (filter.isActive || groupByAddon)
                            ? PolarL10n.string(
                                "apple_detail.noSourcesForEpisodeMatchFilters",
                                defaultValue: "No sources for this episode match the active filters."
                            )
                            : PolarL10n.string(
                                "apple_detail.noSourcesForThisEpisode",
                                defaultValue: "No sources found for this episode."
                            )
                    VStack(spacing: 10) {
                        Text(noticeText)
                            .font(.polar(14, relativeTo: .subheadline))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .multilineTextAlignment(.center)
                        if filter.isActive || groupByAddon {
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
                                .padding(.vertical, 9)
                                .frame(minHeight: 38)
                                .background(PolarColors.fill3, in: Capsule())
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                }

                if groupByAddon && !matchedMain.isEmpty {
                    ForEach(groupedAddonSections, id: \.addon) { group in
                        sectionKicker("\(group.addon) · \(PolarL10n.shared.formatNumber(group.rows.count))")
                        ForEach(group.rows) { row in
                            if row.showLeadingHairline { rowHairline }
                            sourceRow(row.item, featured: false, lastUsed: row.id == markedRowID ? lastUsed : nil)
                        }
                    }
                } else {
                    if let bestItem {
                        sectionKicker(PolarL10n.string("apple_detail.sourceSortBestMatch", defaultValue: "Best Match"))
                        sourceRow(bestItem, featured: true, lastUsed: bestMatchesLastUsed ? lastUsed : nil)
                    }

                    if !moreRows.isEmpty {
                        sectionKicker(
                            showBest
                                ? PolarL10n.string("apple_detail.moreSources", defaultValue: "More Sources")
                                : PolarL10n.string("apple_detail.allSources", defaultValue: "All Sources")
                        )
                        ForEach(moreRows) { row in
                            if row.showLeadingHairline { rowHairline }
                            sourceRow(row.item, featured: false, lastUsed: row.id == markedRowID ? lastUsed : nil)
                        }
                    }
                }

                if !softRows.isEmpty {
                    sectionKicker(PolarL10n.string("apple_detail.otherSources", defaultValue: "Other Sources"))
                    ForEach(softRows) { row in
                        if row.showLeadingHairline { rowHairline }
                        sourceRow(row.item, featured: false, lastUsed: row.id == markedRowID ? lastUsed : nil)
                    }
                }

                if !otherEpRows.isEmpty {
                    sectionKicker(PolarL10n.string("apple_detail.otherEpisodes", defaultValue: "Other Episodes"))
                    let rows = makeRows(otherEpRows, section: "otherEp")
                    ForEach(rows) { row in
                        if row.showLeadingHairline { rowHairline }
                        sourceRow(row.item, featured: false, lastUsed: nil)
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
            .padding(.bottom, isCompactHeight ? 24 : 140)
        }
        .polarImmediateScrollTouches()
        .refreshable {
            await performLoad(applyDefaultFilter: false)
        }
        .overlay(alignment: .top) {
            if !isCompactHeight {
                LinearGradient(
                    colors: [edgeFadeBaseColor.opacity(0.88), edgeFadeBaseColor.opacity(0)],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 18)
                .allowsHitTesting(false)
            }
        }
        .overlay(alignment: .bottom) {
            if isCompactHeight {
                LinearGradient(
                    colors: [
                        edgeFadeBaseColor.opacity(0),
                        edgeFadeBaseColor.opacity(0.78),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 24)
                .allowsHitTesting(false)
            }
        }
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
                .fixedSize()
                .padding(.horizontal, 6)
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
                .fixedSize()
                .padding(.horizontal, 6)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
                .buttonStyle(.plain)
            }
            Button {
                PolarHaptics.selection()
                withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                    downloadMessage = nil
                    downloadError = false
                    downloadOfflineReady = nil
                }
            } label: {
                Image(systemName: "xmark")
                    .font(.polar(11, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .frame(minWidth: 32, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L10n.Common.close)
        }
        .padding(.leading, 12)
        .padding(.trailing, 4)
        .padding(.vertical, 2)
        .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .padding(.top, 2)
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

    private func sourceRow(_ item: ScoredSourceItem, featured: Bool, lastUsed: LastUsedMatch?) -> some View {
        let dl = model.downloadForVideo(request.videoId)
        let isSameURL = dl?.url == item.source.url
        let isDownloaded = isSameURL && dl?.state == .done
        let isDownloading = isSameURL && (dl?.state == .downloading || dl?.state == .paused)
        let isPausedDownload = isSameURL && dl?.state == .paused
        let canDownload = Self.isDownloadableURL(item.source.url)
        let offlineForRow = isDownloaded ? dl : nil
        let isCurrent = isCurrentSource(item.source)
        return CardlessSourceRow(
            item: item,
            featured: featured,
            isCurrent: isCurrent,
            lastUsed: isCurrent ? nil : lastUsed,
            currentVideoId: request.videoId,
            readiness: readinessByURL[item.source.url],
            isProbing: probingURLs.contains(item.source.url) && readinessByURL[item.source.url] == nil,
            runtimeSec: request.runtimeSec,
            downloadOnly: downloadOnly,
            canDownload: canDownload,
            isDownloaded: isDownloaded,
            isDownloading: isDownloading,
            isPausedDownload: isPausedDownload,
            showDownload: !downloadOnly && onSelectSource == nil && canDownload,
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
                        requestDownload(item.source)
                    }
                } else {
                    select(item.source)
                }
            },
            onDownload: {
                guard !isDownloaded && !isDownloading else { return }
                requestDownload(item.source)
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
        let showAddon = f.addons.count > 1 || filter.addon != nil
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
            .polarImmediateScrollTouches()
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
                    .polarImmediateScrollTouches()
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
                .padding(.horizontal, equalWidth ? 6 : 13)
                .padding(.vertical, isCompactHeight ? 7 : 9)
                .frame(maxWidth: equalWidth ? .infinity : nil, minHeight: isCompactHeight ? 34 : 40)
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
            .padding(.vertical, isCompactHeight ? 7 : 9)
            .frame(maxWidth: expand ? .infinity : nil, minHeight: isCompactHeight ? 34 : 40)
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
                        .padding(.vertical, 2)
                        .frame(minHeight: 18)
                        .background(PolarColors.pillLight, in: Capsule())
                }
            }
            .font(.polar(isCompactHeight ? 13 : 14, weight: .semibold, relativeTo: .subheadline))
            .foregroundStyle(hasActive ? PolarColors.ink : PolarColors.inkSecondary)
            .padding(.horizontal, isCompactHeight ? 12 : 14)
            .padding(.vertical, isCompactHeight ? 7 : 9)
            .frame(maxWidth: expand ? .infinity : nil, minHeight: isCompactHeight ? 34 : 40)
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
                .padding(.vertical, 7)
                .frame(minHeight: 34)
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
                let filteredAddonTotal = facets.addons.reduce(0) { $0 + $1.count }
                VStack(spacing: 6) {
                    addonOptionButton(
                        label: PolarL10n.string("apple_detail.allAddons", defaultValue: "All add-ons"),
                        count: filteredAddonTotal,
                        selected: filter.addon == nil
                    ) {
                        PolarHaptics.selection()
                        filter.addon = nil
                        withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                            subView = .list
                        }
                    }
                    if let selectedAddon = filter.addon,
                       !facets.addons.contains(where: { $0.key == selectedAddon }) {
                        addonOptionButton(
                            label: selectedAddon.isEmpty
                                ? PolarL10n.string("apple_detail.unknownAddon", defaultValue: "Unknown Add-on")
                                : selectedAddon,
                            count: 0,
                            selected: true
                        ) {
                            PolarHaptics.selection()
                            filter.addon = nil
                            withAnimation(PolarMotion.adaptive(PolarMotion.quick, reduced: reduceMotion)) {
                                subView = .list
                            }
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
                .padding(.bottom, isCompactHeight ? 24 : 140)
            }
            .polarImmediateScrollTouches()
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
        let matchedCount = derived.matchedCount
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

                    if f.addons.count > 1 || groupByAddon {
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

                    if derived.hasOtherEpisodes {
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
                .padding(.bottom, isCompactHeight ? 24 : 140)
            }
            .polarImmediateScrollTouches()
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
            .padding(.vertical, isCompactHeight ? 7 : 9)
            .frame(minHeight: isCompactHeight ? 36 : 40)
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
                    let base = i * 4
                    HStack(spacing: 12) {
                        PolarSkeleton(cornerRadius: 0, staggerIndex: base)
                            .frame(width: 18, height: 18)
                        VStack(alignment: .leading, spacing: 7) {
                            PolarSkeleton(cornerRadius: 0, staggerIndex: base + 1)
                                .frame(width: i == 0 ? 170 : 130, height: i == 0 ? 16 : 14)
                            PolarSkeleton(cornerRadius: 0, staggerIndex: base + 2)
                                .frame(width: i == 0 ? 240 : 200, height: 11)
                        }
                        Spacer()
                        PolarSkeleton(cornerRadius: 0, staggerIndex: base + 3)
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
            .padding(.bottom, isCompactHeight ? 24 : 140)
        }
        .scrollDisabled(true)
        .accessibilityHidden(true)
    }

    private func sectionKicker(_ title: String, topPadding: CGFloat = 16) -> some View {
        let isArabic = PolarL10n.isArabicScriptActive
        return Text(isArabic ? title : title.uppercased())
            .font(.polar(11, weight: .semibold, relativeTo: .caption2).monospacedDigit())
            .tracking(isArabic ? 0 : 0.9)
            .foregroundStyle(PolarColors.inkTertiary)
            .padding(.top, isCompactHeight ? min(topPadding, 10) : topPadding)
            .padding(.bottom, 6)
            .accessibilityAddTraits(.isHeader)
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
        cancelReadinessProbes()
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
                runtimeSec: request.runtimeSec,
                fillerEpisodeIDs: request.fillerEpisodeIDs
            )
        }
    }

    private func playOffline(_ download: OfflineDownload) {
        guard !blockedByViewingLimit else { return }
        cancelReadinessProbes()
        PolarHaptics.impact(.light)
        let playback = download.asPlaybackRequest(
            resumeAt: effectiveResumePosition(),
            episodes: request.episodes,
            isAnime: request.isAnime,
            runtimeSec: request.runtimeSec,
            fillerEpisodeIDs: request.fillerEpisodeIDs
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

    private static func isDownloadableURL(_ raw: String) -> Bool {
        guard let url = URL(string: raw.trimmingCharacters(in: .whitespacesAndNewlines)),
              let scheme = url.scheme?.lowercased(),
              scheme == "http" || scheme == "https",
              let host = url.host, !host.isEmpty else {
            return false
        }
        return true
    }

    private func requestDownload(_ source: Source) {
        guard Self.isDownloadableURL(source.url) else {
            PolarHaptics.error()
            downloadError = true
            downloadOfflineReady = nil
            downloadMessage = PolarL10n.string(
                "apple_detail.sourceNotDownloadableMessage",
                defaultValue: "Only direct HTTP/HTTPS streams can be downloaded for offline viewing."
            )
            return
        }
        if let existing = model.downloadForVideo(request.videoId),
           existing.state == .done,
           existing.url != source.url {
            PolarHaptics.warning()
            pendingOverwriteSource = source
            return
        }
        startDownload(source)
    }

    private func startDownload(_ source: Source) {
        guard Self.isDownloadableURL(source.url) else {
            PolarHaptics.error()
            downloadError = true
            downloadOfflineReady = nil
            downloadMessage = PolarL10n.string(
                "apple_detail.sourceNotDownloadableMessage",
                defaultValue: "Only direct HTTP/HTTPS streams can be downloaded for offline viewing."
            )
            return
        }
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
            PolarHaptics.error()
            downloadError = true
            downloadOfflineReady = nil
            downloadMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func loadProgressEntries() {
        progressTask?.cancel()
        if progressSnapshot != nil { return }
        guard let client = model.client else {
            progressEntries = []
            return
        }
        let metaId = request.card.id
        progressTask = Task { @MainActor in
            let entries = await Self.resolveProgressEntries(client: client, metaId: metaId)
            guard !Task.isCancelled else { return }
            progressEntries = entries
        }
    }

    private func loadProgressEntriesAsync() async {
        progressTask?.cancel()
        progressTask = nil
        if progressSnapshot != nil { return }
        guard let client = model.client else {
            progressEntries = []
            return
        }
        let metaId = request.card.id
        let entries = await Self.resolveProgressEntries(client: client, metaId: metaId)
        guard !Task.isCancelled else { return }
        progressEntries = entries
    }

    private nonisolated static func resolveProgressEntries(
        client: PolarClient,
        metaId: String
    ) async -> [Resume] {
        let work = Task.detached(priority: .userInitiated) { () -> [Resume] in
            guard !Task.isCancelled else { return [] }
            return client.progressFor(metaId: metaId)
        }
        return await withTaskCancellationHandler {
            await work.value
        } onCancel: {
            work.cancel()
        }
    }

    private func triggerReload(applyDefaultFilter: Bool) {
        loadTask?.cancel()
        cancelReadinessProbes()
        loadTask = Task { @MainActor in
            await loadSources(applyDefaultFilter: applyDefaultFilter)
        }
    }

    private func performLoad(applyDefaultFilter: Bool) async {
        loadTask?.cancel()
        cancelReadinessProbes()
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
        cancelReadinessProbes()
        readinessByURL = [:]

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
        let nextDerived = buildDerivedSources(
            response: result,
            generation: generation,
            filter: nextFilter,
            hideAnime4k: hideAnime4k
        )

        // Commit response, computed default filter, cached facets/lists, and `loading = false`
        // together so there is no 1-frame unfiltered flash (#18 P1.8).
        response = result
        filter = nextFilter
        derived = nextDerived
        loading = false

        startReadinessProbes(for: nextDerived.filteredSources, generation: generation)
    }

    /// Selects the next unprobed candidate batch: the top 6 filtered non-`otherEpisode` sources,
    /// or — if all top 6 already returned `.notReady` — the next unprobed fallback candidate (up to #12).
    private func nextReadinessProbeBatch(from candidates: [ScoredSourceItem]) -> [ScoredSourceItem] {
        var seen = Set<String>()
        var ordered: [ScoredSourceItem] = []
        ordered.reserveCapacity(min(candidates.count, 12))
        for item in candidates where !item.source.otherEpisode {
            let url = item.source.url
            guard !url.isEmpty, seen.insert(url).inserted else { continue }
            ordered.append(item)
            if ordered.count == 12 { break }
        }
        let topSix = Array(ordered.prefix(6))
        let unprobedTopSix = topSix.filter { readinessByURL[$0.source.url] == nil }
        if !unprobedTopSix.isEmpty {
            return unprobedTopSix
        }
        guard !topSix.isEmpty, topSix.allSatisfy({ readinessByURL[$0.source.url] == .notReady }) else {
            return []
        }
        if let fallback = ordered.dropFirst(6).first(where: { readinessByURL[$0.source.url] != .notReady }),
           readinessByURL[fallback.source.url] == nil {
            return [fallback]
        }
        return []
    }

    /// Probes readiness concurrently for the top 6 unprobed *filtered* candidates (`READY_CHECKS`)
    /// (and falls through to the next unprobed candidate if all top 6 fail `.notReady`),
    /// batching probe arrivals over a 90ms window so rapid bursts invalidate the list once.
    private func startReadinessProbes(for candidates: [ScoredSourceItem], generation: UInt64) {
        guard let client = model.client else { return }
        // Flush any completed probe results buffered during the 90ms batch window before re-evaluating
        // candidates (e.g., on filter changes) so completed probes are never discarded and re-fetched.
        if generation == loadGeneration {
            readinessBuffer.flushNow { batch in
                for (batchURL, batchStatus) in batch {
                    readinessByURL[batchURL] = batchStatus
                    probingURLs.remove(batchURL)
                }
            }
        }
        let toProbe = nextReadinessProbeBatch(from: candidates)
        guard !toProbe.isEmpty else {
            if !probingURLs.isEmpty {
                cancelReadinessProbes()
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
                        guard generation == loadGeneration, probeGen == readinessGeneration else { return }
                        readinessBuffer.enqueue(url: url, status: status) { batch in
                            guard generation == loadGeneration, probeGen == readinessGeneration else { return }
                            for (batchURL, batchStatus) in batch {
                                readinessByURL[batchURL] = batchStatus
                                probingURLs.remove(batchURL)
                            }
                        }
                    }
                }
            }
            await MainActor.run {
                guard !Task.isCancelled, generation == loadGeneration, probeGen == readinessGeneration else { return }
                readinessBuffer.flushNow { batch in
                    for (batchURL, batchStatus) in batch {
                        readinessByURL[batchURL] = batchStatus
                        probingURLs.remove(batchURL)
                    }
                }
                probingURLs.subtract(probedURLs)
                readinessTask = nil
                if !nextReadinessProbeBatch(from: derived.filteredSources).isEmpty {
                    startReadinessProbes(for: derived.filteredSources, generation: generation)
                }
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
    let lastUsed: LastUsedMatch?
    let currentVideoId: String
    let readiness: StreamReadiness?
    let isProbing: Bool
    let runtimeSec: Double?
    let downloadOnly: Bool
    let canDownload: Bool
    let isDownloaded: Bool
    let isDownloading: Bool
    let isPausedDownload: Bool
    let showDownload: Bool
    let onPick: () -> Void
    let onDownload: () -> Void
    let onPlayOffline: (() -> Void)?
    let onViewDownloads: () -> Void
    let onInspect: () -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.polarAccentHex) private var accentHex
    @ScaledMetric(relativeTo: .footnote) private var lastUsedIconSize: CGFloat = 15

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
        SourceFilterState.badges(for: item.quality, maxCount: 5)
    }

    private var lastUsedLabel: String? {
        guard !isCurrent, let lastUsed else { return nil }
        return lastUsed.detailLabel(currentVideoId: currentVideoId, forTV: false)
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

    private func rowAccessibilityLabel(
        lastUsedLabel: String?,
        badges: [SourceBadge],
        detailText: String,
        sizeText: String?,
        bitrateText: String?
    ) -> String {
        var parts: [String] = [titleText]
        if let lastUsedLabel {
            parts.append(lastUsedLabel)
        }
        if !badges.isEmpty {
            parts.append(badges.map(\.label).joined(separator: ", "))
        }
        if !isCurrent {
            if isProbing {
                parts.append(
                    PolarL10n.string(
                        "apple_detail.checkingStreamReadiness",
                        defaultValue: "Checking stream readiness…"
                    )
                )
            } else if readiness == .ready {
                parts.append(
                    PolarL10n.string(
                        "apple_detail.readinessReady",
                        defaultValue: "Ready"
                    )
                )
            }
        }
        if isDownloading && !isDownloaded {
            parts.append(
                isPausedDownload
                    ? PolarL10n.string("apple_detail.downloadPaused", defaultValue: "Download paused")
                    : PolarL10n.string("apple_detail.downloading", defaultValue: "Downloading")
            )
        }
        if !detailText.isEmpty {
            parts.append(detailText)
        }
        if let sizeText {
            parts.append(sizeText)
        }
        if let bitrateText {
            parts.append(bitrateText)
        }
        if featured && !item.reasons.isEmpty {
            parts.append(item.reasons.prefix(3).joined(separator: ", "))
        }
        return parts.joined(separator: ", ")
    }

    var body: some View {
        let sizeText = self.sizeText
        let bitrateText = self.estimatedBitrateText
        let rowBadges = self.badges
        let lastUsedLabel = self.lastUsedLabel
        let lastUsedColor = PolarColors.lastUsedAccent(forHex: accentHex, lightBackground: colorScheme == .light)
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
            } else if downloadOnly && !canDownload && !isDownloading {
                parts.append(PolarL10n.string("apple_detail.streamOnly", defaultValue: "Stream only"))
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
                        } else if lastUsedLabel != nil {
                            PolarLastUsedGlyph(size: lastUsedIconSize)
                                .foregroundStyle(lastUsedColor)
                        } else if isReady {
                            Image(systemName: "bolt.fill")
                                .font(.polar(13, relativeTo: .footnote))
                                .foregroundStyle(PolarColors.good)
                        } else if featured {
                            Image(systemName: "star.fill")
                                .font(.polar(12, relativeTo: .footnote))
                                .foregroundStyle(PolarColors.ink)
                        } else if downloadOnly {
                            if isDownloaded {
                                Image(systemName: "arrow.down.circle.fill")
                                    .font(.polar(13, weight: .semibold, relativeTo: .footnote))
                                    .foregroundStyle(PolarColors.good)
                            } else if isDownloading {
                                Image(systemName: isPausedDownload ? "pause.circle" : "arrow.down.circle")
                                    .font(.polar(13, weight: .semibold, relativeTo: .footnote))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            } else if canDownload {
                                Image(systemName: "arrow.down.to.line")
                                    .font(.polar(13, weight: .semibold, relativeTo: .footnote))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            } else {
                                Color.clear
                            }
                        } else {
                            Color.clear
                        }
                    }
                    .frame(width: 18)
                    .accessibilityHidden(true)

                    // Center text + crisp outlined micro-badges (wraps cleanly on narrow screens / AX Dynamic Type)
                    VStack(alignment: .leading, spacing: 4) {
                        if let lastUsedLabel {
                            Text(lastUsedLabel.uppercased())
                                .font(.polar(10.5, weight: .bold, relativeTo: .caption2))
                                .tracking(PolarL10n.isArabicScriptActive ? 0 : 0.7)
                                .foregroundStyle(lastUsedColor)
                                .lineLimit(1)
                        }

                        FlowLayout(spacing: 6) {
                            Text(titleText)
                                .font(.polar(featured ? 17 : 16, weight: (featured || isCurrent) ? .bold : .semibold, relativeTo: .headline).monospacedDigit())
                                .tracking(-0.2)
                                .foregroundStyle(featured || isCurrent || isNotReady || lastUsedLabel != nil ? PolarColors.ink : PolarColors.ink.opacity(0.9))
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
                                    .padding(.vertical, 2)
                                    .frame(minHeight: 18)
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
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(
                rowAccessibilityLabel(
                    lastUsedLabel: lastUsedLabel,
                    badges: rowBadges,
                    detailText: detailText,
                    sizeText: sizeText,
                    bitrateText: bitrateText
                )
            )
            .accessibilityAddTraits(isCurrent ? .isSelected : [])

            if showDownload || isDownloaded || isDownloading {
                downloadAccessory
            }
        }
        .opacity(isNotReady || (downloadOnly && !canDownload && !isDownloaded && !isDownloading) ? 0.68 : 1)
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
                if !downloadOnly || (canDownload && !isDownloading) {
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
    let lastUsed: LastUsedMatch?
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
        if let lastUsed {
            parsed.append((
                PolarL10n.string("apple_detail.sourceLastUsed", defaultValue: "Last used"),
                lastUsed.infoValue()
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
