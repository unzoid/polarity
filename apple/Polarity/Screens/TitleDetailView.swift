import AVFoundation
import AVKit
import PolarKit
import SwiftUI

/// The title detail screen (`src/phone/TitleBody.tsx`, `src/desk/TitleDialog.tsx`, and `AnimeTitle.tsx`),
/// natively crafted on `PolarColors.titlePage`: a stretchy 16:9 media header with bottom-left logo and
/// Liquid Glass media controls inside `ScrollView`, compact sticky `PinnedBar` on scroll, stacked pill CTAs,
/// icon action bar with accent press/active states, sticky sliding-underline text tabs, 2-column iPad
/// metadata layout, and cached episode/rating derived models.
struct TitleDetailView: View {
    enum DetailTab: String, Identifiable {
        case episodes = "Episodes"
        case collection = "Collection"
        case moreLikeThis = "More Like This"
        case details = "Details"
        case trailers = "Trailers & More"
        var id: String { rawValue }

        var localizedLabel: String {
            switch self {
            case .episodes: L10n.Detail.episodes
            case .collection: PolarL10n.string("apple_detail.tabCollection", defaultValue: "Collection")
            case .moreLikeThis: L10n.Detail.moreLikeThis
            case .details: L10n.Detail.details
            case .trailers: PolarL10n.string("apple_detail.tabTrailersAndMore", defaultValue: "Trailers & More")
            }
        }
    }

    let card: Card
    var anime: AnimeCard? = nil
    @Bindable var model: AppModel
    var inDrawer: Bool = false
    var isTop: Bool = true
    var onClose: (() -> Void)? = nil
    var onBack: (() -> Void)? = nil
    var onDragChanged: ((CGFloat) -> Void)? = nil
    var onDragEnded: ((CGFloat, CGFloat) -> Void)? = nil
    /// Optional episode deep-link target forwarded from `TitleDrawerEntry` (Calendar / Notifications).
    var initialSeason: Int? = nil
    var initialEpisode: Int? = nil
    var initialVideoId: String? = nil
    /// Extra bottom safe area inset passed by `TitleDrawerOverlay` on compact widths.
    var drawerBottomInset: CGFloat = 0

    @Environment(\.titleDrawer) private var drawer
    /// The sheet's motion is over: the tab's content (most of the page) is built only then.
    @Environment(\.drawerSettled) private var settled
    @Environment(\.motionReduced) private var motionReduced
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarSpoilers) private var spoilers
    @Environment(\.polarToast) private var polarToast
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.openURL) private var openURL

    @AppStorage("polarity.prefs.animeTitles") private var animeTitles = "english"
    @AppStorage("polarity.prefs.animeScoreFormat") private var animeScoreFormat = "ten"
    @AppStorage("polarity.prefs.animeSpoilerTags") private var animeSpoilerTags = false

    @State private var title: Title?
    @State private var richInfo: TitleRichInfo?
    @State private var collectionCards: [Card] = []
    @State private var episodeOrderOptions: [EpisodeOrderOption] = []
    @State private var activeOrderResult: EpisodeOrderResult?
    @State private var selectedPersonRef: PersonLookupRef?
    @State private var showingWatchParty = false
    @State private var metaError: String?
    @State private var playTarget: PlayTargetInfo?
    @State private var ratings: TitleRatings?
    @State private var trailer: TrailerVideo?
    @State private var related: [Card] = []
    @State private var progressByVideo: [String: Resume] = [:]
    @State private var selectedSeason: UInt32 = 1
    @State private var selectedChunkId: Int = 1
    @State private var selectedTab: DetailTab = .episodes
    /// Where the tab just chosen sits from the last one, so its content slides in from that side.
    @State private var tabEdge: Edge = .trailing
    @Namespace private var tabUnderline
    @Namespace private var stickyTabUnderline
    @State private var expandOverview = false
    @State private var expandCast = false
    @State private var sourceSheet: SourceSheetRequest?
    @State private var sourceSheetDownloadOnly = false
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var offlinePlayback: PlaybackSessionRequest?
    @State private var showingPlaylistPicker = false
    @State private var fullTrailerSheet: FullTrailerSheetItem?
    @State private var showingRateSheet = false
    @State private var confirmingPrimaryDownloadDelete = false
    @State private var animeIdentity: AnimeShowIdentity?
    @State private var animeDetails: AnimeDetailsInfo?
    @State private var flagsBySeason: [UInt32: EpisodeFlagSet] = [:]
    @State private var continuousFlags: EpisodeFlagSet?
    @State private var episodeRatings: [String: EpisodeRatingInfo] = [:]
    @State private var showingRatings = false
    @State private var pendingRatingsEpisode: Episode?
    @State private var batchDownloading = false
    @State private var seasonDownloadTask: Task<Void, Never>?
    @State private var inlineNotice: String?
    @State private var saveHaptic = 0
    @State private var loadingMeta = true
    @State private var artTint: ArtTint?

    // Cached derived episode models (updated via revision counters, never recomputed in `body`, #19 P1.11)
    @State private var cachedRatingGrid = RatingGridModel(episodes: [], ratings: [:])
    @State private var cachedHasWorthShowingRatings = false
    @State private var cachedContinuousChunks: (groups: [EpisodeChunkGroup], absoluteNumbers: [String: UInt32], groupOf: [String: Int]) = ([], [:], [:])
    @State private var cachedIsContinuousAnime = false
    @State private var cachedSeasons: [UInt32] = []
    @State private var cachedRegularSeasonCount = 0
    @State private var cachedRegularEpisodeCount = 0
    @State private var cachedEpisodesBySeason: [UInt32: [Episode]] = [:]
    @State private var cachedEpisodeById: [String: Episode] = [:]
    @State private var cachedRatingsByKey: [String: Double] = [:]
    @State private var episodesRevision: UInt64 = 0
    @State private var computedEpisodesRevision: UInt64 = 0
    @State private var computedAnimeIdentity: AnimeShowIdentity?
    @State private var episodeRatingsRevision: UInt64 = 0
    @State private var detailLoadTask: Task<Void, Never>?
    @State private var didFinishFullDetailLoad = false
    @State private var progressRefreshTask: Task<Void, Never>?
    @State private var episodeOrderTask: Task<Void, Never>?
    @State private var loadingFlagSeasons: Set<UInt32> = []
    @State private var ratingGridTask: Task<Void, Never>?
    @State private var ratingGridGeneration: UInt64 = 0
    @State private var trailerLoadTask: Task<Void, Never>?

    // Scroll & drawer pull-to-dismiss state (isolated out of `TitleDetailView.body`)
    @State private var overscrollState = DetailOverscrollState()
    @State private var dragCoordinator = DrawerScrollDragCoordinator()
    @State private var showPinnedBar = false
    @State private var showStickyTabs = false
    @State private var personCardOpenTask: Task<Void, Never>?
    @State private var activeDetailLoadKey: String?

    private nonisolated static let pinnedScrollBarHeight: CGFloat = 52.5

    // Inline muted backdrop trailer preview (10Hz clock isolated in `TrailerClockState`)
    @State private var trailerClock = TrailerClockState()
    @State private var backdropPlayer: AVPlayer?
    @State private var backdropTrailerMuted = true
    @State private var backdropTrailerEnded = false
    @State private var backdropTrailerFailed = false
    @State private var backdropAudioSessionExclusive = false
    @State private var trailerEndObserver: NSObjectProtocol?
    @State private var trailerFailedToEndObserver: NSObjectProtocol?
    @State private var trailerStatusObservation: NSKeyValueObservation?
    @State private var trailerTimeObserver: Any?
    @State private var trailerSessionId = UUID()
    @State private var isDisappeared = false
    @State private var isClosing = false

    private enum ViewingLimitVerdict: Equatable {
        case show
        case wait
        case hide
    }

    @State private var viewingLimitVerdict: ViewingLimitVerdict = .wait

    private var isRegular: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var isCompactHeight: Bool {
        verticalSizeClass == .compact
    }

    private var horizontalGutter: CGFloat {
        isRegular ? 24 : 20
    }

    private var activeViewingLimit: ViewingLimit {
        ViewingLimit.active(for: model)
    }

    private var isViewingAllowed: Bool {
        !activeViewingLimit.isRestricted || viewingLimitVerdict == .show
    }

    private var activeCard: Card {
        title?.card ?? card
    }

    private var isSeries: Bool {
        activeCard.kind == "series"
    }

    private var isAnime: Bool {
        anime != nil || animeIdentity?.isAnime == true
    }

    private var resolvedImdbId: String? {
        if card.id.hasPrefix("tt") { return card.id }
        if activeCard.id.hasPrefix("tt") { return activeCard.id }
        if let id = animeIdentity?.imdbId, id.hasPrefix("tt") { return id }
        return nil
    }

    private var resolvedLogoURL: String? {
        if let logo = activeCard.logo, !logo.isEmpty { return logo }
        if let logo = anime?.logo, !logo.isEmpty { return logo }
        return nil
    }

    private var activeDownloadBatch: (label: String, episodes: [Episode]) {
        if cachedIsContinuousAnime {
            let chunks = cachedContinuousChunks
            if let active = chunks.groups.first(where: { $0.id == selectedChunkId }) ?? chunks.groups.first {
                return (active.label, active.episodes)
            }
        }
        let label = selectedSeason == 0
            ? L10n.Media.specials
            : L10n.Media.seasonNumber(season: Int(selectedSeason))
        return (label, seasonEpisodes)
    }

    private func episodeDisplayCode(season: UInt32, episode: UInt32, videoId: String) -> String {
        if season == 0 {
            return PolarL10n.format("apple_detail.specialNumber", defaultValue: "Special %1$lld", Int64(episode))
        }
        if cachedIsContinuousAnime, let abs = cachedContinuousChunks.absoluteNumbers[videoId] {
            return L10n.Media.episodeNumber(episode: Int(abs))
        }
        return "S\(season):E\(episode)"
    }

    private var hasRatingsGrid: Bool {
        model.settings.ratingsEnabled && isSeries && !episodeRatings.isEmpty && cachedHasWorthShowingRatings
    }

    private var hasTrailerAction: Bool {
        trailer != nil || (richInfo?.trailerYtId?.isEmpty == false)
    }

    private var hasTrailersTab: Bool {
        hasTrailerAction || !(richInfo?.extras.isEmpty ?? true)
    }

    private var availableTabs: [DetailTab] {
        var list: [DetailTab] = []
        if isSeries { list.append(.episodes) }
        if richInfo?.collection != nil { list.append(.collection) }
        list.append(.moreLikeThis)
        if isAnime, animeDetails != nil || anime != nil { list.append(.details) }
        if hasTrailersTab { list.append(.trailers) }
        return list
    }

    private var shownTab: DetailTab {
        availableTabs.contains(selectedTab) ? selectedTab : (availableTabs.first ?? .moreLikeThis)
    }

    private var seasonEpisodes: [Episode] {
        cachedEpisodesBySeason[selectedSeason] ?? []
    }

    private var estimatedRuntimeSeconds: Double? {
        if let sec = polarParseRuntimeSeconds(title?.runtime) { return sec }
        if let mins = anime?.duration ?? animeDetails?.duration, mins > 0 {
            return Double(mins) * 60.0
        }
        return nil
    }

    private var runtimeLabel: String? {
        if let rt = title?.runtime, !rt.isEmpty { return rt }
        if let d = anime?.duration ?? animeDetails?.duration {
            return L10n.Media.runtimeMinutes(minutes: Int(d))
        }
        return nil
    }

    private var anyModalPresented: Bool {
        sourceSheet != nil
            || offlinePlayback != nil
            || showingRatings
            || fullTrailerSheet != nil
            || showingPlaylistPicker
            || showingRateSheet
            || selectedPersonRef != nil
            || showingWatchParty
            || model.showingSettings
            || model.showingProfileSwitcher
            || model.showingWatchParty
            || model.showingSignIn
            || model.pendingLocalFilePlayback != nil
    }

    /// Prevents sending a bare series `metaId` (`tt…` without `:s:e`) before `playTarget` resolves or
    /// when metadata fails to load (`#19` P0.2).
    private var isPrimaryActionBlocked: Bool {
        (isSeries && playTarget == nil) || (metaError != nil && title == nil)
    }

    /// True ONLY when a resume row represents an unfinished in-progress playback (`> 30s` and below
    /// `PolarWatched.threshold`), so completed/watched titles never seek to `100%` or display `"0m left"` (`#19` P0.1).
    private func isResumable(_ resume: Resume?) -> Bool {
        guard let r = resume, r.duration > 0 else { return false }
        return r.position > 30 && r.progressFraction < PolarWatched.threshold
    }

    private func resumablePosition(for resume: Resume?) -> Double {
        guard let r = resume, isResumable(r) else { return 0 }
        return r.position
    }

    private var primaryResumeAt: Double {
        if let r = activeResume {
            return resumablePosition(for: r)
        }
        if let targetAt = playTarget?.resumeAt, targetAt > 30 {
            return targetAt
        }
        return 0
    }

    private var currentPartyMedia: PartyMediaInfo {
        let label = primarySubtitle.map { "\(displayedTitle) · \($0)" } ?? displayedTitle
        return PartyMediaInfo(
            kind: activeCard.kind,
            metaId: card.id,
            videoId: primaryVideoId,
            label: label,
            releaseHint: nil,
            url: nil
        )
    }

    /// Preferred title name honoring Settings → Anime → Anime Titles (`english`, `romaji`, `native`).
    private var displayedTitle: String {
        guard let anime else { return activeCard.name }
        let ordered: [String?]
        switch animeTitles {
        case "romaji": ordered = [anime.titleRomaji, anime.titleEnglish, anime.titleNative]
        case "native": ordered = [anime.titleNative, anime.titleRomaji, anime.titleEnglish]
        default: ordered = [anime.titleEnglish, anime.titleRomaji, anime.titleNative]
        }
        return ordered.compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }.first { !$0.isEmpty } ?? activeCard.name
    }

    private func formattedAnimeScore(_ score10: Float) -> String {
        switch animeScoreFormat {
        case "percent", "hundred":
            return "\(Int((Double(score10) * 10).rounded()))%"
        case "five":
            return String(format: "%.1f", Double(score10) / 2.0)
        default:
            return String(format: "%.1f", score10)
        }
    }

    private var movieIsWatched: Bool {
        guard !isSeries, let r = progressByVideo[card.id], r.duration > 0 else { return false }
        return r.progressFraction >= PolarWatched.threshold
    }

    /// Text-only share item (title, year, and official IMDb reference when available — never stream/source links).
    private var shareItem: String {
        let year = activeCard.releaseInfo?.firstMatch(of: /\d{4}/).map { String($0.output) }
        let base = year.map { "\(displayedTitle) (\($0))" } ?? displayedTitle
        if let imdb = resolvedImdbId {
            return "\(base) — https://www.imdb.com/title/\(imdb)/"
        }
        return base
    }

    private func computedHeaderHeight(for size: CGSize) -> CGFloat {
        let aspect16x9 = size.width * 9.0 / 16.0
        if isRegular {
            return min(max(300, aspect16x9), min(460, size.height * 0.48))
        }
        if isCompactHeight {
            return min(168, max(136, (size.height * 0.39).rounded()))
        }
        let isLandscape = size.width > size.height
        if isLandscape {
            return min(max(150, aspect16x9), size.height * 0.50)
        }
        return min(max(210, aspect16x9), size.height * 0.42)
    }

    var body: some View {
        applyPresentationLifecycleModifiers(
            applyDataLifecycleModifiers(
                applyModalPresentations(detailStage)
            )
        )
    }

    private var detailStage: some View {
        GeometryReader { geo in
            let headerHeight = computedHeaderHeight(for: geo.size)
            let _ = { dragCoordinator.stageTopGlobalY = geo.frame(in: .global).minY }()

            if activeViewingLimit.isRestricted && viewingLimitVerdict == .hide {
                restrictedTitleView
            } else if activeViewingLimit.isRestricted && viewingLimitVerdict == .wait {
                VStack(spacing: 0) {
                    if inDrawer {
                        restrictedTopBar
                    }
                    Spacer()
                    PolarSpinner()
                    Spacer()
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(PolarColors.titlePage.ignoresSafeArea())
            } else {
                ZStack(alignment: .top) {
                    PolarColors.titlePage.ignoresSafeArea()

                    if let artTint {
                        LinearGradient(
                            stops: [
                                .init(color: artTint.color(for: colorScheme).opacity(colorScheme == .light ? 0.34 : 0.45), location: 0.0),
                                .init(color: artTint.color(for: colorScheme).opacity(colorScheme == .light ? 0.14 : 0.18), location: 0.42),
                                .init(color: PolarColors.titlePage.opacity(0), location: 1.0),
                            ],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                        .frame(height: min(geo.size.height * 0.62, headerHeight + 240))
                        .ignoresSafeArea(edges: inDrawer ? .horizontal : [.top, .horizontal])
                        .allowsHitTesting(false)
                    }

                    detailScrollView(containerSize: geo.size, headerHeight: headerHeight)

                    // Compact sticky pinned bar on scroll (`PinnedBar` parity, #19 P0.4)
                    // with sticky text tabs directly below once scrolled past the inline tab bar.
                    if showPinnedBar {
                        VStack(spacing: 0) {
                            pinnedScrollBar
                            if showStickyTabs {
                                tabsBar(underlineNamespace: stickyTabUnderline)
                                    .padding(.horizontal, horizontalGutter)
                                    .background {
                                        PolarColors.titlePage.opacity(0.92)
                                            .background(.ultraThinMaterial)
                                            .ignoresSafeArea(edges: .horizontal)
                                    }
                            }
                        }
                        .transition(motionReduced ? .opacity : .opacity.combined(with: .move(edge: .top)))
                        .zIndex(20)
                    } else if inDrawer || hasTrailerAction {
                        floatingDrawerChrome
                            .zIndex(20)
                    }
                }
                .animation(PolarMotion.adaptive(PolarMotion.quick, reduced: motionReduced), value: showPinnedBar)
                .navigationTitle("")
            }
        }
        .navigationBarTitleDisplayMode(.inline)
    }

    private func applyModalPresentations<Content: View>(_ content: Content) -> some View {
        content
            .fullScreenCover(item: $sourceSheet, onDismiss: {
                sourceSheetDownloadOnly = false
                if openSettingsAfterSourcesDismiss {
                    openSettingsAfterSourcesDismiss = false
                    model.showingSettings = true
                }
                scheduleProgressRefresh()
            }) { request in
                let isAutoStartPlayer = request.autoStart && !sourceSheetDownloadOnly
                SourcesOverlayView(
                    request: request,
                    model: model,
                    downloadOnly: sourceSheetDownloadOnly,
                    onRequestSettings: { openSettingsAfterSourcesDismiss = true }
                )
                .polarPreferences(model.settings)
                .environment(\.polarToast, polarToast)
                .preferredColorScheme(isAutoStartPlayer ? .dark : model.settings.resolvedColorScheme)
            }
            .fullScreenCover(isPresented: $showingRatings, onDismiss: {
                if let ep = pendingRatingsEpisode {
                    pendingRatingsEpisode = nil
                    openEpisode(ep)
                }
            }) {
                EpisodeRatingsOverlay(
                    showName: displayedTitle,
                    grid: cachedRatingGrid,
                    deferOpenToPresenter: true,
                    onOpen: { ep in pendingRatingsEpisode = ep }
                )
                .polarPreferences(model.settings)
                .environment(\.polarToast, polarToast)
                .preferredColorScheme(model.settings.resolvedColorScheme)
            }
            .fullScreenCover(item: $fullTrailerSheet) { item in
                TrailerPlayerSheet(
                    title: displayedTitle,
                    trailer: item.trailer,
                    youtubeFallbackKey: richInfo?.trailerYtId
                )
                .polarPreferences(model.settings)
                .environment(\.polarToast, polarToast)
            }
            .sheet(isPresented: $showingPlaylistPicker) {
                PlaylistPickerSheet(card: activeCard, model: model)
                    .polarPreferences(model.settings)
                    .environment(\.polarToast, polarToast)
                    .preferredColorScheme(model.settings.resolvedColorScheme)
            }
            .sheet(isPresented: $showingRateSheet) {
                TitleRateSheet(
                    titleName: displayedTitle,
                    kind: activeCard.kind,
                    metaId: card.id,
                    model: model
                ) { message, succeeded in
                    if let polarToast {
                        polarToast.show(message, tone: succeeded ? .success : .warning)
                    } else {
                        inlineNotice = message
                    }
                }
                .polarPreferences(model.settings)
                .environment(\.polarToast, polarToast)
                .preferredColorScheme(model.settings.resolvedColorScheme)
            }
            .sheet(isPresented: $showingWatchParty) {
                WatchPartySheetView(
                    model: model,
                    currentMedia: currentPartyMedia,
                    currentPosition: primaryResumeAt,
                    currentPaused: true
                )
                .polarPreferences(model.settings)
                .environment(\.polarToast, polarToast)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
                .presentationBackground(PolarColors.sheet)
            }
            .sheet(item: $selectedPersonRef) { personRef in
                PersonDetailSheet(
                    tmdbId: personRef.tmdbId,
                    fallbackName: personRef.name,
                    model: model
                ) { tappedCard in
                    selectedPersonRef = nil
                    personCardOpenTask?.cancel()
                    personCardOpenTask = nil
                    if inDrawer {
                        drawer?.push(card: tappedCard)
                    } else {
                        personCardOpenTask = Task { @MainActor in
                            do {
                                try await Task.sleep(for: .milliseconds(180))
                            } catch {
                                return
                            }
                            guard !Task.isCancelled, !isDisappeared, !isClosing, isTop else { return }
                            personCardOpenTask = nil
                            drawer?.open(card: tappedCard)
                        }
                    }
                }
                .polarPreferences(model.settings)
                .environment(\.polarToast, polarToast)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .presentationBackground(PolarColors.sheet)
            }
            .fullScreenCover(item: $offlinePlayback, onDismiss: {
                scheduleProgressRefresh()
            }) { playback in
                PlayerView(request: playback, model: model)
                    .polarPreferences(model.settings)
                    .environment(\.polarToast, polarToast)
            }
            .confirmationDialog(
                PolarL10n.string("apple_detail.deleteOfflineDownloadConfirmTitle", defaultValue: "Delete Offline Download?"),
                isPresented: $confirmingPrimaryDownloadDelete,
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_detail.deleteDownload", defaultValue: "Delete Download"), role: .destructive) {
                    model.deleteDownload(id: primaryVideoId)
                }
                Button(L10n.Common.cancel, role: .cancel) {}
            }
    }

    private var detailLoadKey: String {
        "\(card.id)|\(model.client != nil)|\(model.accountStatus.activeProfileId ?? "")|\(activeViewingLimit.cacheKey)"
    }

    private func startDetailLoadIfNeeded(force: Bool = false, preserveLoadedTitle: Bool = false) {
        guard model.client != nil else { return }
        let key = detailLoadKey
        if !force, activeDetailLoadKey == key, (detailLoadTask != nil || (title != nil && didFinishFullDetailLoad)) {
            return
        }
        activeDetailLoadKey = key
        detailLoadTask?.cancel()
        detailLoadTask = Task {
            await loadDetails(preserveLoadedTitle: preserveLoadedTitle)
        }
    }

    private func scheduleProgressRefresh() {
        guard !isClosing, !isDisappeared, model.client != nil else { return }
        progressRefreshTask?.cancel()
        progressRefreshTask = Task {
            await refreshProgressAndPlayTarget()
        }
    }

    private func applyDataLifecycleModifiers<Content: View>(_ content: Content) -> some View {
        content
            .onChange(of: detailLoadKey) { _, _ in
                guard !isDisappeared, !isClosing else { return }
                startDetailLoadIfNeeded(force: true)
            }
            .task(id: headerArt ?? "") {
                let extracted = await ArtTintExtractor.shared.tint(for: headerArt)
                guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
                if motionReduced {
                    artTint = extracted
                } else {
                    withAnimation(PolarMotion.imageFade) {
                        artTint = extracted
                    }
                }
            }
            .task(id: "\(activeCard.id)|\(ratings?.rated ?? "")|\(model.accountStatus.activeProfileId ?? "")|\(activeViewingLimit.cacheKey)") {
                await evaluateViewingLimit()
            }
            .task(id: "\(card.id)|\(selectedSeason)|\(cachedIsContinuousAnime)|\(animeIdentity?.malId ?? 0)") {
                await loadFlags(for: selectedSeason)
            }
            .onChange(of: episodesRevision) { _, newRev in
                guard newRev != computedEpisodesRevision else { return }
                recomputeDerivedEpisodeCaches()
            }
            .onChange(of: episodeRatingsRevision) { _, _ in
                recomputeRatingGrid()
            }
            .onChange(of: animeIdentity) { _, newIdentity in
                guard title != nil, newIdentity != computedAnimeIdentity else { return }
                recomputeContinuousChunks()
            }
            .onChange(of: model.progressRevision) { _, _ in
                guard isTop, !isClosing, !isDisappeared else { return }
                scheduleProgressRefresh()
            }
            .onChange(of: model.continueWatching) { _, _ in
                guard isTop, !isClosing, !isDisappeared else { return }
                scheduleProgressRefresh()
            }
            .onChange(of: model.watchHistory) { _, _ in
                guard isTop, !isClosing, !isDisappeared else { return }
                scheduleProgressRefresh()
            }
    }

    private func applyPresentationLifecycleModifiers<Content: View>(_ content: Content) -> some View {
        content
            .onChange(of: drawer?.isClosing ?? false) { _, closing in
                if closing {
                    beginClosingCleanup()
                } else {
                    resumeFromCancelledClose()
                }
            }
            .onChange(of: model.selectedTab) { _, _ in
                personCardOpenTask?.cancel()
                personCardOpenTask = nil
            }
            .onAppear(perform: handleViewAppear)
            .onChange(of: scenePhase) { _, phase in
                if phase != .active {
                    trailerClock.isScrubbing = false
                    trailerClock.wasPlayingBeforeScrub = false
                    detachTrailerTimeObserver(from: backdropPlayer)
                    backdropPlayer?.pause()
                } else {
                    resumeBackdropTrailerIfEligible()
                }
            }
            .onChange(of: isTop) { _, nowTop in
                if !nowTop {
                    personCardOpenTask?.cancel()
                    personCardOpenTask = nil
                    teardownBackdropTrailer()
                } else {
                    if title != nil && !isClosing && !isDisappeared {
                        scheduleProgressRefresh()
                    }
                    resumeBackdropTrailerIfEligible()
                }
            }
            .onChange(of: anyModalPresented) { _, modalOpen in
                if modalOpen {
                    trailerClock.isScrubbing = false
                    trailerClock.wasPlayingBeforeScrub = false
                    detachTrailerTimeObserver(from: backdropPlayer)
                    backdropPlayer?.pause()
                } else {
                    resumeBackdropTrailerIfEligible()
                }
            }
            .onDisappear(perform: handleViewDisappear)
    }

    private func handleViewAppear() {
        isDisappeared = false
        isClosing = false
        startDetailLoadIfNeeded()
        let hasTitle = title != nil
        if hasTitle && computedEpisodesRevision != episodesRevision {
            recomputeDerivedEpisodeCaches()
        } else if hasTitle && !episodeRatings.isEmpty && cachedRatingGrid.rows.isEmpty && ratingGridTask == nil {
            recomputeRatingGrid()
        }
    }

    private func handleViewDisappear() {
        isDisappeared = true
        personCardOpenTask?.cancel()
        personCardOpenTask = nil
        detailLoadTask?.cancel()
        detailLoadTask = nil
        progressRefreshTask?.cancel()
        progressRefreshTask = nil
        episodeOrderTask?.cancel()
        episodeOrderTask = nil
        loadingFlagSeasons.removeAll()
        ratingGridTask?.cancel()
        ratingGridTask = nil
        ratingGridGeneration &+= 1
        trailerLoadTask?.cancel()
        trailerLoadTask = nil
        seasonDownloadTask?.cancel()
        seasonDownloadTask = nil
        batchDownloading = false
        teardownBackdropTrailer()
    }

    private struct DerivedEpisodeCaches: Sendable {
        let isContinuousAnime: Bool
        let seasons: [UInt32]
        let regularSeasonCount: Int
        let regularEpisodeCount: Int
        let episodesBySeason: [UInt32: [Episode]]
        let episodeById: [String: Episode]
        let continuousChunks: (groups: [EpisodeChunkGroup], absoluteNumbers: [String: UInt32], groupOf: [String: Int])

        static let empty = DerivedEpisodeCaches(
            isContinuousAnime: false,
            seasons: [],
            regularSeasonCount: 0,
            regularEpisodeCount: 0,
            episodesBySeason: [:],
            episodeById: [:],
            continuousChunks: ([], [:], [:])
        )
    }

    private nonisolated static func buildDerivedEpisodeCaches(
        episodes: [Episode],
        isAnime: Bool,
        animeSeasons: [AnimeSeasonMapping]
    ) -> DerivedEpisodeCaches {
        guard !episodes.isEmpty else { return .empty }
        var seenSeasons = Set<UInt32>()
        var orderedSeasons: [UInt32] = []
        var regularSeasonCount = 0
        var regularEpisodeCount = 0
        var bySeason: [UInt32: [Episode]] = [:]
        var byId: [String: Episode] = [:]
        byId.reserveCapacity(episodes.count)
        for ep in episodes {
            if seenSeasons.insert(ep.season).inserted {
                orderedSeasons.append(ep.season)
                if ep.season > 0 {
                    regularSeasonCount += 1
                }
            }
            if ep.season > 0 {
                regularEpisodeCount += 1
            }
            bySeason[ep.season, default: []].append(ep)
            if byId[ep.id] == nil {
                byId[ep.id] = ep
            }
        }
        let continuous = AnimeContinuousOrder.isContinuousLongAnime(
            episodes: episodes,
            isAnime: isAnime,
            animeSeasons: animeSeasons
        )
        let chunks = continuous
            ? AnimeContinuousOrder.chunkGroups(episodes: episodes)
            : ([], [:], [:])
        return DerivedEpisodeCaches(
            isContinuousAnime: continuous,
            seasons: orderedSeasons,
            regularSeasonCount: regularSeasonCount,
            regularEpisodeCount: regularEpisodeCount,
            episodesBySeason: bySeason,
            episodeById: byId,
            continuousChunks: chunks
        )
    }

    private func applyDerivedEpisodeCaches(
        _ derived: DerivedEpisodeCaches,
        forRevision revision: UInt64,
        identity: AnimeShowIdentity?
    ) {
        cachedIsContinuousAnime = derived.isContinuousAnime
        cachedSeasons = derived.seasons
        cachedRegularSeasonCount = derived.regularSeasonCount
        cachedRegularEpisodeCount = derived.regularEpisodeCount
        cachedEpisodesBySeason = derived.episodesBySeason
        cachedEpisodeById = derived.episodeById
        cachedContinuousChunks = derived.continuousChunks
        computedEpisodesRevision = revision
        computedAnimeIdentity = identity
        recomputeRatingGrid()
    }

    private func recomputeDerivedEpisodeCaches() {
        let derived = Self.buildDerivedEpisodeCaches(
            episodes: title?.episodes ?? [],
            isAnime: isAnime,
            animeSeasons: animeIdentity?.seasons ?? []
        )
        applyDerivedEpisodeCaches(derived, forRevision: episodesRevision, identity: animeIdentity)
    }

    private func recomputeRatingGrid() {
        ratingGridTask?.cancel()
        ratingGridTask = nil
        ratingGridGeneration &+= 1
        let generation = ratingGridGeneration

        guard !isClosing, !isDisappeared else { return }

        let ratings = episodeRatings
        guard !ratings.isEmpty else {
            if !cachedRatingGrid.rows.isEmpty {
                cachedRatingGrid = RatingGridModel(episodes: [], ratings: [:])
            }
            if cachedHasWorthShowingRatings {
                cachedHasWorthShowingRatings = false
            }
            if !cachedRatingsByKey.isEmpty {
                cachedRatingsByKey = [:]
            }
            return
        }

        let episodes = title?.episodes ?? []
        guard !episodes.isEmpty else {
            if !cachedRatingGrid.rows.isEmpty {
                cachedRatingGrid = RatingGridModel(episodes: [], ratings: [:])
            }
            if cachedHasWorthShowingRatings {
                cachedHasWorthShowingRatings = false
            }
            return
        }

        ratingGridTask = Task { @MainActor in
            let work = Task.detached(priority: .userInitiated) { () -> (RatingGridModel, Bool)? in
                guard !Task.isCancelled else { return nil }
                let grid = RatingGridModel(episodes: episodes, ratings: ratings)
                guard !Task.isCancelled else { return nil }
                let worthShowing = grid.worthShowing
                return (grid, worthShowing)
            }
            let result = await withTaskCancellationHandler {
                await work.value
            } onCancel: {
                work.cancel()
            }
            guard let result,
                  !Task.isCancelled,
                  !isClosing,
                  !isDisappeared,
                  ratingGridGeneration == generation else { return }
            cachedRatingGrid = result.0
            cachedHasWorthShowingRatings = result.1
            ratingGridTask = nil
        }
    }

    private func recomputeContinuousChunks() {
        let episodes = title?.episodes ?? []
        let continuous = AnimeContinuousOrder.isContinuousLongAnime(
            episodes: episodes,
            isAnime: isAnime,
            animeSeasons: animeIdentity?.seasons ?? []
        )
        computedAnimeIdentity = animeIdentity
        if continuous != cachedIsContinuousAnime {
            cachedIsContinuousAnime = continuous
        }
        if continuous {
            if cachedContinuousChunks.groups.isEmpty && !episodes.isEmpty {
                cachedContinuousChunks = AnimeContinuousOrder.chunkGroups(episodes: episodes)
            }
        } else if !cachedContinuousChunks.groups.isEmpty {
            cachedContinuousChunks = ([], [:], [:])
        }
    }

    private func triggerClose() {
        beginClosingCleanup()
        onClose?()
    }

    private func beginClosingCleanup() {
        guard !isClosing else { return }
        isClosing = true
        personCardOpenTask?.cancel()
        personCardOpenTask = nil
        detailLoadTask?.cancel()
        detailLoadTask = nil
        progressRefreshTask?.cancel()
        progressRefreshTask = nil
        episodeOrderTask?.cancel()
        episodeOrderTask = nil
        loadingFlagSeasons.removeAll()
        ratingGridTask?.cancel()
        ratingGridTask = nil
        ratingGridGeneration &+= 1
        trailerLoadTask?.cancel()
        trailerLoadTask = nil
        seasonDownloadTask?.cancel()
        seasonDownloadTask = nil
        batchDownloading = false
        trailerClock.isScrubbing = false
        trailerClock.wasPlayingBeforeScrub = false
        backdropPlayer?.pause()
        teardownBackdropTrailer()
    }

    private func resumeFromCancelledClose() {
        guard isClosing else { return }
        isClosing = false
        guard !isDisappeared else { return }
        if title == nil || !didFinishFullDetailLoad {
            startDetailLoadIfNeeded(force: true, preserveLoadedTitle: title != nil)
        } else {
            if computedEpisodesRevision != episodesRevision {
                recomputeDerivedEpisodeCaches()
            } else if !episodeRatings.isEmpty && cachedRatingGrid.rows.isEmpty && ratingGridTask == nil {
                recomputeRatingGrid()
            }
            scheduleProgressRefresh()
            resumeBackdropTrailerIfEligible()
        }
    }

    private func resumeBackdropTrailerIfEligible() {
        guard isTop,
              !isDisappeared,
              !isClosing,
              scenePhase == .active,
              !anyModalPresented,
              !backdropTrailerEnded,
              !backdropTrailerFailed,
              !trailerClock.isScrubbing,
              isViewingAllowed,
              model.settings.trailerAutoplay,
              !motionReduced else { return }
        if let backdropPlayer {
            if dragCoordinator.isHeroOffScreen && backdropTrailerMuted {
                trailerClock.pausedForOffScreen = true
                return
            }
            trailerClock.pausedForOffScreen = false
            if !dragCoordinator.isHeroOffScreen {
                if let item = backdropPlayer.currentItem {
                    handleBackdropTimeTick(time: backdropPlayer.currentTime(), item: item)
                }
                attachTrailerTimeObserver(player: backdropPlayer, sessionId: trailerSessionId)
            }
            configureBackdropAudioSession(muted: backdropTrailerMuted)
            backdropPlayer.play()
        } else if trailerLoadTask == nil, let trailer {
            startBackdropTrailer(trailer)
        }
    }

    // MARK: Main ScrollView with Stretchy 16:9 Media & Sticky Text Tabs

    private var tabSwapTransition: AnyTransition {
        guard !motionReduced else { return .opacity.animation(PolarMotion.reduced) }
        let travel: CGFloat = tabEdge == .trailing ? 24 : -24
        let anim = Animation.timingCurve(0.23, 1, 0.32, 1, duration: 0.24)
        return .asymmetric(
            insertion: .opacity.combined(with: .offset(x: travel)).animation(anim),
            removal: .opacity.combined(with: .offset(x: -travel)).animation(anim)
        )
    }

    @ViewBuilder
    private func detailScrollView(containerSize: CGSize, headerHeight: CGFloat) -> some View {
        let pinnedThreshold = max(64, headerHeight - 64)
        let heroOffScreenThreshold = max(64, headerHeight)
        let trackOverscroll = inDrawer || !motionReduced
        let inlineTabsHidden = showPinnedBar && showStickyTabs

        let baseScroll = ScrollView(showsIndicators: false) {
            LazyVStack(alignment: .leading, spacing: 0) {
                if #unavailable(iOS 18.0) {
                    // Scroll offset tracker for iOS 17 fallback
                    Color.clear
                        .frame(height: 0)
                        .background(
                            GeometryReader { proxy in
                                Color.clear.preference(
                                    key: DetailScrollOffsetKey.self,
                                    value: -proxy.frame(in: .named("detailScroll")).minY
                                )
                            }
                        )
                }

                stretchyMediaHeader(width: containerSize.width, baseHeight: headerHeight)
                    .zIndex(2)

                detailAboveTabsContent(containerWidth: containerSize.width)
                    .padding(.horizontal, horizontalGutter)
                    .padding(.top, 8)
                    .padding(.bottom, 12)
                    .zIndex(1)

                tabsBar(underlineNamespace: tabUnderline)
                    .padding(.horizontal, horizontalGutter)
                    .background(PolarColors.titlePage)
                    .opacity(inlineTabsHidden ? 0 : 1)
                    .allowsHitTesting(!inlineTabsHidden)
                    .accessibilityHidden(inlineTabsHidden)
                    .onGeometryChange(for: Bool.self) { proxy in
                        proxy.frame(in: .named("detailScroll")).minY <= Self.pinnedScrollBarHeight
                    } action: { shouldPin in
                        if shouldPin != showStickyTabs {
                            showStickyTabs = shouldPin
                        }
                    }
                    .zIndex(5)

                Group {
                    if settled {
                        ZStack(alignment: .topLeading) {
                            tabBody
                                .id(shownTab)
                                .transition(tabSwapTransition)
                        }
                        .frame(maxWidth: .infinity, alignment: .topLeading)
                        .transition(.opacity.animation(PolarMotion.adaptive(.easeOut(duration: 0.2), reduced: motionReduced)))
                    } else {
                        Color.clear.frame(height: 400)
                    }
                }
                .padding(.horizontal, horizontalGutter)
                .padding(.top, 14)
                .padding(.bottom, max(44, drawerBottomInset + 28))
                .clipped()
            }
        }
        .polarImmediateScrollTouches()
        .coordinateSpace(name: "detailScroll")
        .scrollDismissesKeyboard(.interactively)

        let dismissModifier = DrawerPullToDismissModifier(
            enabled: inDrawer,
            coordinator: dragCoordinator,
            trailerClock: trailerClock,
            headerHeight: headerHeight,
            onDragChanged: onDragChanged,
            onDragEnded: onDragEnded
        )

        if #available(iOS 18.0, *) {
            baseScroll
                .onScrollGeometryChange(for: DetailScrollChromeState.self) { geo in
                    let offset = geo.contentOffset.y + geo.contentInsets.top
                    let nextOverscroll: CGFloat = (trackOverscroll && offset < 0)
                        ? (offset * 2).rounded() / 2
                        : 0
                    let headerBucket: Int = if inDrawer && offset > 0 && offset < heroOffScreenThreshold {
                        Int((offset / 8).rounded())
                    } else if offset >= heroOffScreenThreshold {
                        -1
                    } else {
                        0
                    }
                    return DetailScrollChromeState(
                        showPinnedBar: offset > pinnedThreshold,
                        isHeroOffScreen: offset >= heroOffScreenThreshold,
                        isAtTop: offset <= 2,
                        overscrollY: nextOverscroll,
                        headerOffsetBucket: headerBucket
                    )
                } action: { _, next in
                    if next.showPinnedBar != showPinnedBar {
                        showPinnedBar = next.showPinnedBar
                    }
                    dragCoordinator.isScrollAtTop = next.isAtTop
                    dragCoordinator.scrollOffsetY = next.headerOffsetBucket < 0
                        ? heroOffScreenThreshold
                        : CGFloat(next.headerOffsetBucket) * 8
                    handleHeroVisibilityChanged(isOffScreen: next.isHeroOffScreen)
                    if next.overscrollY != overscrollState.overscrollY {
                        overscrollState.overscrollY = next.overscrollY
                    }
                }
                .modifier(dismissModifier)
        } else {
            baseScroll
                .onPreferenceChange(DetailScrollOffsetKey.self) { offset in
                    let nextPinned = offset > pinnedThreshold
                    if nextPinned != showPinnedBar {
                        showPinnedBar = nextPinned
                    }
                    dragCoordinator.isScrollAtTop = offset <= 2
                    dragCoordinator.scrollOffsetY = max(0, min(heroOffScreenThreshold, offset))
                    handleHeroVisibilityChanged(isOffScreen: offset >= heroOffScreenThreshold)
                    let nextOverscroll: CGFloat = (trackOverscroll && offset < 0)
                        ? (offset * 2).rounded() / 2
                        : 0
                    if nextOverscroll != overscrollState.overscrollY {
                        overscrollState.overscrollY = nextOverscroll
                    }
                }
                .modifier(dismissModifier)
        }
    }

    // MARK: Above-Tabs Content (1-col on Compact, 1.5fr / 1fr 2-col on Regular iPad)

    @ViewBuilder
    private func detailAboveTabsContent(containerWidth: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            if let sub = animeSubtitle {
                Text(sub)
                    .font(.polar(13, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineLimit(1)
            }

            if let metaError, title == nil {
                PolarErrorState(
                    title: PolarL10n.string("apple_detail.couldntLoadDetailsTitle", defaultValue: "Couldn't Load Full Details"),
                    message: metaError,
                    retryTitle: PolarL10n.string("apple_detail.tryAgain", defaultValue: "Try Again"),
                    onRetry: { startDetailLoadIfNeeded(force: true) }
                )
                .background(PolarColors.fill1, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            }

            let useTwoColumn = (isRegular && containerWidth >= 660) || (isCompactHeight && containerWidth >= 600)
            if useTwoColumn {
                let columnSpacing: CGFloat = isRegular ? 28 : 20
                let rightRatio: CGFloat = isRegular ? 0.38 : 0.35
                let rightMin: CGFloat = isRegular ? 220 : 200
                HStack(alignment: .top, spacing: columnSpacing) {
                    VStack(alignment: .leading, spacing: 10) {
                        factsAndRatingsBlock
                        primaryButtons
                        resumeOrNextBlock
                        taglineAndSynopsisBlock
                        awardsBlock
                        iconActionBar
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .layoutPriority(1.5)

                    regularMetadataColumn
                        .frame(
                            width: max(rightMin, (containerWidth - horizontalGutter * 2 - columnSpacing) * rightRatio),
                            alignment: .leading
                        )
                }
            } else {
                factsAndRatingsBlock
                primaryButtons
                resumeOrNextBlock
                taglineAndSynopsisBlock
                awardsBlock
                iconActionBar
                creditsLines(includeWriters: true)
            }

            if let notice = inlineNotice {
                Text(notice)
                    .font(.polar(.caption, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
    }

    private var hasExtraRatingServices: Bool {
        RatingPillsRow.hasNonImdbScores(ratings: ratings, settings: model.settings)
    }

    private var inlineImdbScore: String? {
        guard model.settings.ratingsEnabled,
              model.settings.ratingsImdb,
              !hasExtraRatingServices else {
            return nil
        }
        return RatingPillsRow.formattedImdbScore(
            ratings: ratings,
            fallbackImdbRating: anime == nil ? activeCard.rating : nil
        )
    }

    @ViewBuilder
    private var factsAndRatingsBlock: some View {
        VStack(alignment: .leading, spacing: 6) {
            factsRow

            if model.settings.ratingsEnabled && hasExtraRatingServices {
                RatingPillsRow(
                    ratings: ratings,
                    settings: model.settings,
                    onArtwork: false,
                    fallbackImdbRating: anime == nil ? activeCard.rating : nil,
                    titleName: displayedTitle,
                    kind: activeCard.kind,
                    imdbId: resolvedImdbId,
                    tmdbId: richInfo?.tmdbId,
                    malId: anime?.malId ?? animeIdentity?.malId ?? animeDetails?.malId
                )
            }

            if let airing = airingLine {
                Text(airing)
                    .font(.polar(13, weight: .semibold).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
    }

    @ViewBuilder
    private var resumeOrNextBlock: some View {
        if let resume = activeResume, isResumable(resume) {
            resumeIndicator(resume)
        } else if playTarget?.kind == .next, let sub = primarySubtitle {
            Text(sub)
                .font(.polar(.subheadline, weight: .bold))
                .foregroundStyle(PolarColors.ink)
        }
    }

    @ViewBuilder
    private var taglineAndSynopsisBlock: some View {
        let tagline = richInfo?.tagline?.trimmingCharacters(in: .whitespacesAndNewlines)
        let desc = synopsis
        if (tagline != nil && !(tagline?.isEmpty ?? true)) || (desc != nil && !(desc?.isEmpty ?? true)) || loadingMeta {
            VStack(alignment: .leading, spacing: 4) {
                if let tagline, !tagline.isEmpty {
                    Text("“\(tagline)”")
                        .font(.polar(13.5, weight: .medium))
                        .italic()
                        .foregroundStyle(PolarColors.inkSecondary)
                }

                let showingSynopsisSkeleton = (desc == nil || (desc?.isEmpty ?? true)) && loadingMeta
                ZStack(alignment: .topLeading) {
                    if let desc, !desc.isEmpty {
                        overviewSection(desc)
                            .transition(.opacity)
                    } else if loadingMeta {
                        VStack(alignment: .leading, spacing: 6) {
                            PolarSkeleton(cornerRadius: 0, staggerIndex: 1).frame(height: 12)
                            PolarSkeleton(cornerRadius: 0, staggerIndex: 2).frame(height: 12)
                            PolarSkeleton(cornerRadius: 0, staggerIndex: 3).frame(height: 12).frame(maxWidth: 220)
                        }
                        .transition(.opacity)
                    }
                }
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: motionReduced), value: showingSynopsisSkeleton)
            }
        }
    }

    @ViewBuilder
    private var awardsBlock: some View {
        if let awards = ratings?.awards, !awards.isEmpty, awards.lowercased() != "n/a" {
            Label(awards, systemImage: "trophy.fill")
                .font(.polar(.caption, weight: .medium))
                .foregroundStyle(PolarColors.inkSecondary)
                .lineLimit(2)
        }
    }

    /// Right-hand `1fr` column for iPad `.regular` and wide phone-landscape 2-column metadata grid (`#20` Sec 5 & 6).
    @ViewBuilder
    private var regularMetadataColumn: some View {
        VStack(alignment: .leading, spacing: isCompactHeight ? 10 : 14) {
            creditsLines(includeWriters: false)

            let extraFacts = richMetadataPairs
            if !extraFacts.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(extraFacts, id: \.0) { label, value in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(label)
                                .polarText(.micro)
                                .foregroundStyle(PolarColors.inkTertiary)
                            Text(value)
                                .font(.polar(13.5, weight: .medium))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }
                }
                .padding(isCompactHeight ? 12 : 14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(PolarColors.titleCard, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                )
            }
        }
    }

    private var richMetadataPairs: [(String, String)] {
        var out: [(String, String)] = []
        if let status = richInfo?.status, !status.isEmpty {
            out.append((PolarL10n.string("apple_detail.metaStatus", defaultValue: "Status"), Self.tmdbStatusLabel(status)))
        }
        if let released = richInfo?.released, !released.isEmpty {
            out.append((
                isSeries
                    ? PolarL10n.string("apple_detail.metaFirstAired", defaultValue: "First Aired")
                    : PolarL10n.string("apple_detail.metaReleased", defaultValue: "Released"),
                released
            ))
        }
        if let writers = richInfo?.writers, !writers.isEmpty {
            out.append((PolarL10n.string("apple_detail.metaWriters", defaultValue: "Writers"), writers.prefix(4).joined(separator: ", ")))
        }
        if let lang = richInfo?.originalLanguage, !lang.isEmpty {
            let localized = PolarL10n.shared.locale.localizedString(forLanguageCode: lang)?.localizedCapitalized ?? lang.uppercased()
            out.append((PolarL10n.string("apple_detail.metaLanguage", defaultValue: "Language"), localized))
        }
        if let orig = richInfo?.originalTitle, !orig.isEmpty, orig.lowercased() != displayedTitle.lowercased() {
            out.append((PolarL10n.string("apple_detail.metaOriginalTitle", defaultValue: "Original Title"), orig))
        }
        return out
    }

    // MARK: Stretchy 16:9 Media Header with Bottom-Left Logo & Sticky Pinned Bar

    private var headerArt: String? {
        activeCard.background ?? anime?.background ?? activeCard.poster ?? anime?.poster
    }

    private var headerArtFallback: String? {
        let primary = headerArt
        let candidates = [anime?.background, activeCard.poster, anime?.poster]
        return candidates.compactMap { $0 }.first { !$0.isEmpty && $0 != primary }
    }

    private func stretchyMediaHeader(width: CGFloat, baseHeight: CGFloat) -> some View {
        let logoInsetH: CGFloat = isRegular ? 24 : 20
        let logoMaxWidth = resolvedLogoURL != nil
            ? max(140, width * 0.46)
            : max(180, width - logoInsetH * 2)
        let showingLogoSkeleton = displayedTitle.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && loadingMeta

        return ZStack(alignment: .bottomLeading) {
            PolarColors.titlePage

            StretchyMediaBackdrop(
                width: width,
                baseHeight: baseHeight,
                headerArt: headerArt,
                headerArtFallback: headerArtFallback,
                backdropPlayer: backdropPlayer,
                backdropTrailerEnded: backdropTrailerEnded,
                inDrawer: inDrawer,
                overscrollState: overscrollState
            )

            // Media fade into `PolarColors.titlePage` starting at 40% (light 26%) per #20 Sec 5.
            LinearGradient(
                stops: colorScheme == .light
                    ? [
                        .init(color: Color.black.opacity(0.28), location: 0.0),
                        .init(color: .clear, location: 0.22),
                        .init(color: .clear, location: 0.26),
                        .init(color: PolarColors.titlePage.opacity(0.58), location: 0.62),
                        .init(color: PolarColors.titlePage.opacity(0.92), location: 0.88),
                        .init(color: PolarColors.titlePage, location: 1.0),
                    ]
                    : [
                        .init(color: Color.black.opacity(0.40), location: 0.0),
                        .init(color: .clear, location: 0.26),
                        .init(color: .clear, location: 0.40),
                        .init(color: PolarColors.titlePage.opacity(0.62), location: 0.72),
                        .init(color: PolarColors.titlePage.opacity(0.94), location: 0.90),
                        .init(color: PolarColors.titlePage, location: 1.0),
                    ],
                startPoint: .top,
                endPoint: .bottom
            )
            .frame(height: baseHeight)
            .allowsHitTesting(false)

            // Bottom-left logo (`inset 24 / 20 compact, bottom 18, <= 46% x 108`, #20 Sec 5)
            ZStack(alignment: .bottomLeading) {
                if showingLogoSkeleton {
                    PolarSkeleton(cornerRadius: 0, staggerIndex: 0)
                        .frame(width: 190, height: 28)
                        .transition(.opacity)
                } else {
                    PolarTitleLogo(
                        logoURL: resolvedLogoURL,
                        backdropURL: headerArt,
                        title: displayedTitle,
                        spot: .detail,
                        maxHeight: isRegular ? 108 : (isCompactHeight ? 56 : 88),
                        alignment: .bottomLeading,
                        fallbackFont: .polar(26, weight: .bold, relativeTo: .title2)
                    )
                    .frame(maxWidth: logoMaxWidth, alignment: .bottomLeading)
                    .transition(.opacity)
                }
            }
            .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: motionReduced), value: showingLogoSkeleton)
            .padding(.horizontal, logoInsetH)
            .padding(.bottom, isCompactHeight ? 14 : 18)
            .zIndex(10)
        }
        .frame(height: baseHeight, alignment: .bottom)
        .overlay(alignment: .bottom) {
            BackdropTrailerSeekBarHost(
                clock: trailerClock,
                horizontalInset: logoInsetH,
                onScrubBegin: beginTrailerScrub(atFraction:),
                onScrubChange: updateTrailerScrub(toFraction:),
                onScrubEnd: commitTrailerScrub(toFraction:),
                onScrubCancel: cancelTrailerScrub
            )
        }
    }

    @ViewBuilder
    private var trailerMediaButton: some View {
        if backdropPlayer != nil {
            mediaButton(
                backdropTrailerEnded ? "arrow.counterclockwise" : (backdropTrailerMuted ? "speaker.slash.fill" : "speaker.wave.2.fill"),
                label: backdropTrailerEnded
                    ? PolarL10n.string("apple_detail.replayTrailerAccessibility", defaultValue: "Replay trailer")
                    : (backdropTrailerMuted
                        ? PolarL10n.string("apple_detail.unmuteTrailerAccessibility", defaultValue: "Unmute trailer")
                        : PolarL10n.string("apple_detail.muteTrailerAccessibility", defaultValue: "Mute trailer")),
                id: "detail.trailerToggle"
            ) {
                if backdropTrailerEnded {
                    replayBackdropTrailer()
                } else {
                    backdropTrailerMuted.toggle()
                    configureBackdropAudioSession(muted: backdropTrailerMuted)
                    backdropPlayer?.isMuted = backdropTrailerMuted
                }
            }
        } else if let trailer {
            mediaButton(
                "play.rectangle.fill",
                label: PolarL10n.string("apple_detail.watchTrailerAccessibility", defaultValue: "Watch trailer"),
                id: "detail.watchTrailer"
            ) {
                fullTrailerSheet = FullTrailerSheetItem(trailer: trailer)
            }
        } else if let ytId = richInfo?.trailerYtId, !ytId.isEmpty {
            mediaButton(
                "play.rectangle.fill",
                label: PolarL10n.string("apple_detail.watchTrailerAccessibility", defaultValue: "Watch trailer"),
                id: "detail.watchTrailer"
            ) {
                if let url = URL(string: "https://www.youtube.com/watch?v=\(ytId)") {
                    openURL(url)
                }
            }
        }
    }

    private var floatingDrawerChrome: some View {
        HStack {
            if let onBack {
                mediaButton("chevron.backward", label: L10n.Common.back, id: "detail.back", action: onBack)
            }
            Spacer()
            trailingChromeButtons
        }
        .padding(.horizontal, 10)
        .padding(.top, isRegular ? 12 : 10)
    }

    @ViewBuilder
    private var trailingChromeButtons: some View {
        let cluster = HStack(spacing: 2) {
            if hasTrailerAction {
                trailerMediaButton
                    .transition(
                        motionReduced
                            ? .opacity
                            : .scale(scale: 0.78).combined(with: .opacity)
                    )
            }
            if onClose != nil {
                mediaButton("xmark", label: L10n.Common.close, id: "detail.close", action: triggerClose)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.quick, reduced: motionReduced), value: hasTrailerAction)
        .animation(PolarMotion.adaptive(PolarMotion.quick, reduced: motionReduced), value: backdropPlayer != nil)
        .animation(PolarMotion.adaptive(PolarMotion.quick, reduced: motionReduced), value: backdropTrailerEnded)

        #if os(iOS)
        if #available(iOS 26.0, *) {
            GlassEffectContainer(spacing: 8) {
                cluster
            }
        } else {
            cluster
        }
        #else
        cluster
        #endif
    }

    private var pinnedScrollBar: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                if inDrawer, let onBack {
                    pinnedBarButton("chevron.backward", label: L10n.Common.back, id: "detail.back", action: onBack)
                }

                Text(displayedTitle)
                    .font(.polar(16, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, (inDrawer && onBack == nil) ? 6 : 0)

                Button {
                    triggerPrimaryPlay()
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "play.fill")
                            .font(.polar(11, weight: .bold))
                        Text(playTarget?.kind == .resume && isResumable(activeResume) ? L10n.Detail.resume : L10n.Detail.play)
                            .font(.polar(13, weight: .bold))
                    }
                    .foregroundStyle(PolarColors.pillInk)
                    .padding(.horizontal, 12)
                    .frame(height: 30)
                    .background(PolarColors.pillLight, in: Capsule())
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(PolarPressStyle())
                .disabled(isPrimaryActionBlocked)
                .opacity(isPrimaryActionBlocked ? 0.45 : 1)

                if inDrawer, onClose != nil {
                    pinnedBarButton("xmark", label: L10n.Common.close, id: "detail.close", action: triggerClose)
                }
            }
            .padding(.horizontal, 12)
            .frame(height: 52)
            .background {
                PolarColors.titlePage.opacity(0.88)
                    .background(.ultraThinMaterial)
                    .ignoresSafeArea(edges: inDrawer ? .horizontal : [.top, .horizontal])
            }

            Rectangle()
                .fill(PolarColors.hairline)
                .frame(height: 0.5)
                .ignoresSafeArea(edges: .horizontal)
        }
    }

    private func pinnedBarButton(_ icon: String, label: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.polar(14, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .frame(width: 32, height: 32)
                .background(PolarColors.fill3, in: Circle())
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(PolarIconPressStyle())
        .accessibilityLabel(label)
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier(id)
    }

    private func mediaButton(_ icon: String, label: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.polar(14, weight: .bold))
                .foregroundStyle(PolarColors.onArtworkInk)
                .contentTransition(.symbolEffect(.replace))
                .frame(width: 36, height: 36)
                .polarGlass(in: Circle(), interactive: true, onArtwork: true)
                .frame(width: 44, height: 44)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier(id)
    }

    // MARK: Facts, scores, airing

    private var animeSubtitle: String? {
        guard let anime else { return nil }
        let name = displayedTitle.lowercased()
        let candidates: [String?]
        switch animeTitles {
        case "romaji": candidates = [anime.titleEnglish, anime.titleNative, anime.titleRomaji]
        case "native": candidates = [anime.titleRomaji, anime.titleEnglish, anime.titleNative]
        default: candidates = [anime.titleRomaji, anime.titleNative, anime.titleEnglish]
        }
        return candidates.compactMap { $0 }.first { !$0.isEmpty && $0.lowercased() != name }
    }

    private var resolvedAnimeScore10: Float? {
        if let score = anime?.score { return score }
        if let avg = animeDetails?.averageScore, avg > 0 {
            return Float(avg) / 10.0
        }
        return nil
    }

    private var factsRow: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                if model.settings.ratingsEnabled, let score = resolvedAnimeScore10 {
                    HStack(spacing: 4) {
                        Image(systemName: "star.fill")
                            .font(.polar(9, weight: .bold))
                            .foregroundStyle(colorScheme == .light ? Color(polarHex: "#9A7400") : PolarColors.imdbGold)
                        Text(formattedAnimeScore(score))
                            .font(.polar(12, weight: .semibold).monospacedDigit())
                            .foregroundStyle(PolarColors.ink)
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 3)
                    .background(PolarColors.fill2, in: Capsule())
                }

                if let year = activeCard.releaseInfo.flatMap({ $0.firstMatch(of: /\d{4}/).map { String($0.output) } }) {
                    fact(year, prominent: true)
                }

                if let rated = ratings?.rated, !rated.isEmpty {
                    PolarAgeChip(rated: rated)
                }

                if isSeries, !cachedSeasons.isEmpty {
                    let eps = cachedRegularEpisodeCount
                    if cachedIsContinuousAnime {
                        fact(L10n.Media.episodes(count: eps))
                    } else {
                        fact(
                            cachedRegularSeasonCount > 1
                                ? L10n.Media.seasons(count: cachedRegularSeasonCount)
                                : L10n.Media.episodes(count: eps)
                        )
                    }
                    if let runtime = runtimeLabel {
                        fact(runtime)
                    }
                } else if let runtime = runtimeLabel {
                    fact(runtime)
                }

                if let format = anime?.format ?? animeDetails?.format {
                    fact(Self.formatLabel(format))
                }

                if let status = anime?.status ?? animeDetails?.status {
                    fact(Self.statusLabel(status))
                } else if isSeries, let status = richInfo?.status, !status.isEmpty {
                    fact(Self.tmdbStatusLabel(status))
                }

                if let imdbScore = inlineImdbScore {
                    MonochromeImdbInlineBadge(score: imdbScore)
                }
            }
            .lineLimit(1)
        }
        .polarImmediateScrollTouches()
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
    }

    private func fact(_ text: String, prominent: Bool = false) -> some View {
        Text(text)
            .font(.polar(14.5, weight: prominent ? .bold : .regular).monospacedDigit())
            .foregroundStyle(prominent ? PolarColors.ink : PolarColors.inkSecondary)
    }

    static func formatLabel(_ raw: String) -> String {
        switch raw.uppercased() {
        case "TV": return "TV"
        case "TV_SHORT": return PolarL10n.string("apple_detail.formatTvShort", defaultValue: "TV Short")
        case "MOVIE": return L10n.Media.movie
        case "SPECIAL": return PolarL10n.string("apple_detail.formatSpecial", defaultValue: "Special")
        case "OVA": return "OVA"
        case "ONA": return "ONA"
        case "MUSIC": return PolarL10n.string("apple_detail.formatMusic", defaultValue: "Music")
        default: return raw.capitalized
        }
    }

    static func statusLabel(_ raw: String) -> String {
        switch raw.uppercased() {
        case "RELEASING": return PolarL10n.string("apple_detail.statusAiring", defaultValue: "Airing")
        case "FINISHED": return PolarL10n.string("apple_detail.statusFinished", defaultValue: "Finished")
        case "NOT_YET_RELEASED": return L10n.Anime.upcoming
        case "CANCELLED": return PolarL10n.string("apple_detail.statusCancelled", defaultValue: "Cancelled")
        case "HIATUS": return PolarL10n.string("apple_detail.statusOnHiatus", defaultValue: "On Hiatus")
        default: return raw.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }

    static func tmdbStatusLabel(_ raw: String) -> String {
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "returning series":
            return PolarL10n.string("apple_detail.statusReturningSeries", defaultValue: "Returning Series")
        case "ended":
            return PolarL10n.string("apple_detail.statusEnded", defaultValue: "Ended")
        case "in production":
            return PolarL10n.string("apple_detail.statusInProduction", defaultValue: "In Production")
        case "planned":
            return PolarL10n.string("apple_detail.statusPlanned", defaultValue: "Planned")
        case "canceled", "cancelled":
            return PolarL10n.string("apple_detail.statusCancelled", defaultValue: "Cancelled")
        case "released":
            return PolarL10n.string("apple_detail.metaReleased", defaultValue: "Released")
        case "pilot":
            return PolarL10n.string("apple_detail.statusPilot", defaultValue: "Pilot")
        default:
            return raw
        }
    }

    /// "Episode 6 in 2d 4h", while an anime is airing.
    private var airingLine: String? {
        guard let at = anime?.airingAt, let ep = anime?.airingEpisode else { return nil }
        let left = Double(at) - Date().timeIntervalSince1970
        guard left > 0 else { return nil }
        let days = Int(left) / 86_400
        let hours = (Int(left) % 86_400) / 3600
        let mins = (Int(left) % 3600) / 60
        let span: String = if days > 0 {
            PolarL10n.format("apple_detail.airingSpanDaysHours", defaultValue: "%1$lldd %2$lldh", Int64(days), Int64(hours))
        } else if hours > 0 {
            PolarL10n.format("apple_detail.airingSpanHoursMinutes", defaultValue: "%1$lldh %2$lldm", Int64(hours), Int64(mins))
        } else {
            PolarL10n.format("apple_detail.airingSpanMinutes", defaultValue: "%1$lldm", Int64(mins))
        }
        return PolarL10n.format("apple_detail.episodeInSpan", defaultValue: "Episode %1$lld in %2$@", Int64(ep), span)
    }

    // MARK: Play & Download (Stacked Pill CTAs, #20 Sec 5)

    private var primaryVideoId: String {
        playTarget?.videoId ?? card.id
    }

    private var primarySubtitle: String? {
        if let s = playTarget?.season, let e = playTarget?.episode {
            let code = episodeDisplayCode(season: s, episode: e, videoId: primaryVideoId)
            if let epTitle = playTarget?.episodeTitle, !epTitle.isEmpty {
                return "\(code) · \(epTitle)"
            }
            return code
        }
        return nil
    }

    private var activeResume: Resume? {
        progressByVideo[primaryVideoId]
    }

    private var synopsis: String? {
        // Never leak an unwatched/in-progress episode description when Spoilers → Hide Overviews is on (#19 P1.8).
        if !spoilers.hideOverviews,
           isResumable(activeResume),
           let ep = cachedEpisodeById[primaryVideoId],
           let overview = ep.overview,
           !overview.isEmpty {
            return overview
        }
        return title?.description ?? anime?.description.map(Self.cleanDescription)
    }

    /// AniList's descriptions carry HTML line breaks and italics.
    static func cleanDescription(_ raw: String) -> String {
        raw.replacingOccurrences(of: "<br>", with: "\n")
            .replacingOccurrences(of: "<br/>", with: "\n")
            .replacingOccurrences(of: "<br />", with: "\n")
            .replacingOccurrences(of: "<[^>]+>", with: "", options: .regularExpression)
            .replacingOccurrences(of: "\n\n+", with: "\n\n", options: .regularExpression)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var resolvedFillerEpisodeIDs: Set<String> {
        guard isAnime, let episodes = title?.episodes, !episodes.isEmpty else { return [] }
        let useAbs = cachedIsContinuousAnime
        let absNums = cachedContinuousChunks.absoluteNumbers
        let absFlags = continuousFlags ?? EpisodeFlagSet()
        guard !(useAbs ? absFlags.filler.isEmpty : flagsBySeason.values.allSatisfy { $0.filler.isEmpty }) else {
            return []
        }
        var out = Set<String>()
        for ep in episodes where ep.season > 0 {
            let flagNum = useAbs ? (absNums[ep.id] ?? ep.episode) : ep.episode
            if EpisodeFlagLookup.isFiller(
                episode: ep,
                flagNumber: flagNum,
                absoluteFlags: absFlags,
                flagsBySeason: flagsBySeason,
                useAbsoluteFlags: useAbs
            ) {
                out.insert(ep.id)
            }
        }
        return out
    }

    /// `play`: the Play button, which starts the best match by itself when Settings → Sources → Auto-Pick is
    /// on or when resuming (`primaryResumeAt > 0`); Download and Sources always list them.
    private func makePrimarySourceRequest(play: Bool = false) -> SourceSheetRequest {
        let resumeAt = primaryResumeAt
        return SourceSheetRequest(
            card: activeCard,
            videoId: primaryVideoId,
            subtitle: primarySubtitle,
            season: playTarget?.season,
            episode: playTarget?.episode,
            episodeTitle: playTarget?.episodeTitle,
            resumeAt: resumeAt,
            runtimeSec: estimatedRuntimeSeconds,
            episodes: title?.episodes ?? [],
            isAnime: isAnime,
            autoStart: play && (model.settings.autoPickSource || resumeAt > 0),
            fillerEpisodeIDs: resolvedFillerEpisodeIDs
        )
    }

    private func triggerPrimaryPlay() {
        guard !isPrimaryActionBlocked else { return }
        PolarHaptics.impact(.light, intensity: 0.7)
        let currentDownload = model.downloadForVideo(primaryVideoId)
        if let completedOffline = currentDownload, completedOffline.state == .done {
            offlinePlayback = completedOffline.asPlaybackRequest(
                resumeAt: primaryResumeAt,
                episodes: title?.episodes ?? [],
                isAnime: isAnime,
                runtimeSec: estimatedRuntimeSeconds,
                fillerEpisodeIDs: resolvedFillerEpisodeIDs
            )
        } else {
            sourceSheetDownloadOnly = false
            sourceSheet = makePrimarySourceRequest(play: true)
        }
    }

    private var primaryButtons: some View {
        let isWaitingForSeries = isSeries && playTarget == nil && loadingMeta
        let primaryLabel: String = {
            if isWaitingForSeries { return L10n.Common.loading }
            if metaError != nil && title == nil {
                return PolarL10n.string("apple_detail.unavailable", defaultValue: "Unavailable")
            }
            if let target = playTarget {
                if let s = target.season, let e = target.episode {
                    if cachedIsContinuousAnime, s > 0,
                       let abs = cachedContinuousChunks.absoluteNumbers[primaryVideoId] {
                        switch target.kind {
                        case .resume:
                            return isResumable(activeResume)
                                ? PolarL10n.format("apple_detail.resumeEpisodeNumber", defaultValue: "Resume Episode %1$lld", Int64(abs))
                                : PolarL10n.format("apple_detail.playEpisodeNumber", defaultValue: "Play Episode %1$lld", Int64(abs))
                        case .next:
                            return PolarL10n.format("apple_detail.nextEpisodeNumber", defaultValue: "Next: Episode %1$lld", Int64(abs))
                        case .start:
                            return PolarL10n.format("apple_detail.playEpisodeNumber", defaultValue: "Play Episode %1$lld", Int64(abs))
                        }
                    }
                    let code = episodeDisplayCode(season: s, episode: e, videoId: primaryVideoId)
                    switch target.kind {
                    case .resume:
                        return isResumable(activeResume)
                            ? PolarL10n.format("apple_detail.resumeCode", defaultValue: "Resume %1$@", code)
                            : PolarL10n.format("apple_detail.playCode", defaultValue: "Play %1$@", code)
                    case .next:
                        return PolarL10n.format("apple_detail.nextCode", defaultValue: "Next: %1$@", code)
                    case .start:
                        return PolarL10n.format("apple_detail.playCode", defaultValue: "Play %1$@", code)
                    }
                }
                if !isSeries, movieIsWatched {
                    return PolarL10n.string("apple_detail.playAgain", defaultValue: "Play Again")
                }
                switch target.kind {
                case .resume:
                    return isResumable(activeResume) ? L10n.Detail.resume : L10n.Detail.play
                case .next, .start:
                    return L10n.Detail.play
                }
            }
            if !isSeries, movieIsWatched {
                return PolarL10n.string("apple_detail.playAgain", defaultValue: "Play Again")
            }
            return L10n.Detail.play
        }()
        let currentDownload = isPrimaryActionBlocked ? nil : model.downloadForVideo(primaryVideoId)
        let completedOffline = currentDownload.flatMap { $0.state == .done ? $0 : nil }
        let dlTargetLabel: String = {
            if isWaitingForSeries { return PolarL10n.string("apple_detail.download", defaultValue: "Download") }
            if let s = playTarget?.season, let e = playTarget?.episode {
                let code = episodeDisplayCode(season: s, episode: e, videoId: primaryVideoId)
                return PolarL10n.format("apple_detail.downloadTarget", defaultValue: "Download %1$@", code)
            }
            return PolarL10n.string("apple_detail.download", defaultValue: "Download")
        }()

        let playButton = Button {
            triggerPrimaryPlay()
        } label: {
            HStack(spacing: 8) {
                if isWaitingForSeries {
                    ProgressView()
                        .controlSize(.small)
                        .tint(PolarColors.pillInk)
                } else {
                    Image(systemName: completedOffline != nil ? "arrow.down.circle.fill" : "play.fill")
                        .font(.polar(16, weight: .bold))
                }
                Text(
                    completedOffline != nil
                        ? PolarL10n.string("apple_detail.playOffline", defaultValue: "Play Offline")
                        : primaryLabel
                )
                    .polarText(.detailButton)
                    .lineLimit(1)
                    .minimumScaleFactor(0.82)
            }
            .padding(.horizontal, 12)
            .foregroundStyle(PolarColors.pillInk)
            .frame(maxWidth: .infinity)
            .frame(height: 42)
            .background(PolarColors.pillLight, in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(PolarPressStyle())
        .disabled(isPrimaryActionBlocked)
        .opacity(isPrimaryActionBlocked ? 0.55 : 1)
        .accessibilityIdentifier("detail.play")

        let downloadButton = primaryDownloadButton(currentDownload: currentDownload, defaultLabel: dlTargetLabel)

        return Group {
            if isCompactHeight {
                HStack(spacing: 10) {
                    playButton
                    downloadButton
                }
            } else {
                VStack(spacing: 10) {
                    playButton
                    downloadButton
                }
            }
        }
    }

    @ViewBuilder
    private func primaryDownloadButton(currentDownload: OfflineDownload?, defaultLabel: String) -> some View {
        if let dl = currentDownload {
            switch dl.state {
            case .downloading:
                Button {
                    model.pauseDownload(id: dl.id)
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "pause.circle.fill")
                            .font(.polar(16, weight: .semibold))
                        Text(
                            PolarL10n.format(
                                "apple_detail.downloadingPercent",
                                defaultValue: "Downloading %1$lld%%",
                                Int64(Int(dl.progressFraction * 100))
                            )
                        )
                            .font(.polar(16, weight: .semibold).monospacedDigit())
                            .lineLimit(1)
                            .minimumScaleFactor(0.82)
                    }
                    .padding(.horizontal, 12)
                    .foregroundStyle(PolarColors.ink)
                    .frame(maxWidth: .infinity)
                    .frame(height: 42)
                    .background(PolarColors.fill3, in: Capsule())
                    .contentShape(Capsule())
                }
                .buttonStyle(PolarPressStyle())

            case .paused:
                Button {
                    model.resumeDownload(id: dl.id)
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "arrow.clockwise.circle.fill")
                            .font(.polar(16, weight: .semibold))
                        Text(
                            PolarL10n.format(
                                "apple_detail.resumeDownloadPercent",
                                defaultValue: "Resume Download (%1$lld%%)",
                                Int64(Int(dl.progressFraction * 100))
                            )
                        )
                            .font(.polar(16, weight: .semibold).monospacedDigit())
                            .lineLimit(1)
                            .minimumScaleFactor(0.82)
                    }
                    .padding(.horizontal, 12)
                    .foregroundStyle(PolarColors.ink)
                    .frame(maxWidth: .infinity)
                    .frame(height: 42)
                    .background(PolarColors.fill3, in: Capsule())
                    .contentShape(Capsule())
                }
                .buttonStyle(PolarPressStyle())

            case .done:
                Menu {
                    Button {
                        offlinePlayback = dl.asPlaybackRequest(
                            resumeAt: primaryResumeAt,
                            episodes: title?.episodes ?? [],
                            isAnime: isAnime,
                            runtimeSec: estimatedRuntimeSeconds,
                            fillerEpisodeIDs: resolvedFillerEpisodeIDs
                        )
                    } label: {
                        Label(PolarL10n.string("apple_detail.playOffline", defaultValue: "Play Offline"), systemImage: "play.fill")
                    }
                    Button(role: .destructive) {
                        confirmingPrimaryDownloadDelete = true
                    } label: {
                        Label(PolarL10n.string("apple_detail.deleteDownload", defaultValue: "Delete Download"), systemImage: "trash")
                    }
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.polar(16, weight: .semibold))
                            .foregroundStyle(PolarColors.good)
                        Text(PolarL10n.string("apple_detail.downloaded", defaultValue: "Downloaded"))
                            .font(.polar(16, weight: .semibold))
                            .lineLimit(1)
                            .minimumScaleFactor(0.82)
                    }
                    .padding(.horizontal, 12)
                    .foregroundStyle(PolarColors.ink)
                    .frame(maxWidth: .infinity)
                    .frame(height: 42)
                    .background(PolarColors.fill3, in: Capsule())
                    .contentShape(Capsule())
                }

            case .failed:
                Button {
                    model.deleteDownload(id: dl.id)
                    sourceSheetDownloadOnly = true
                    sourceSheet = makePrimarySourceRequest()
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "exclamationmark.arrow.circlepath")
                            .font(.polar(16, weight: .semibold))
                            .foregroundStyle(PolarColors.warning)
                        Text(PolarL10n.string("apple_detail.downloadFailedRetry", defaultValue: "Download Failed · Retry"))
                            .font(.polar(16, weight: .semibold))
                            .lineLimit(1)
                            .minimumScaleFactor(0.82)
                    }
                    .padding(.horizontal, 12)
                    .foregroundStyle(PolarColors.ink)
                    .frame(maxWidth: .infinity)
                    .frame(height: 42)
                    .background(PolarColors.fill3, in: Capsule())
                    .contentShape(Capsule())
                }
                .buttonStyle(PolarPressStyle())
            }
        } else {
            Button {
                guard !isPrimaryActionBlocked else { return }
                sourceSheetDownloadOnly = true
                sourceSheet = makePrimarySourceRequest()
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "arrow.down.to.line")
                        .font(.polar(16, weight: .semibold))
                    Text(defaultLabel)
                        .font(.polar(16, weight: .semibold))
                        .lineLimit(1)
                        .minimumScaleFactor(0.82)
                }
                .padding(.horizontal, 12)
                .foregroundStyle(PolarColors.ink)
                .frame(maxWidth: .infinity)
                .frame(height: 42)
                .background(PolarColors.fill3, in: Capsule())
                .contentShape(Capsule())
            }
            .buttonStyle(PolarPressStyle())
            .disabled(isPrimaryActionBlocked)
            .opacity(isPrimaryActionBlocked ? 0.5 : 1)
        }
    }

    /// 3pt resume bar + `"32m left"` at `12pt ink2` (`#20` Sec 5).
    private func resumeIndicator(_ resume: Resume) -> some View {
        let remaining = max(1, Int(((resume.duration - resume.position) / 60).rounded()))
        let progress = min(max(resume.progressFraction, 0.02), 1.0)
        return VStack(alignment: .leading, spacing: 6) {
            if let sub = primarySubtitle {
                Text(sub)
                    .font(.polar(.subheadline, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
            }
            HStack(spacing: 10) {
                Capsule()
                    .fill(PolarColors.fill4)
                    .overlay(alignment: .leading) {
                        Capsule()
                            .fill(accent)
                            .scaleEffect(x: progress, y: 1, anchor: .leading)
                    }
                    .clipShape(Capsule())
                    .frame(height: 3)

                Text(PolarL10n.format("apple_detail.minutesLeft", defaultValue: "%1$lldm left", Int64(remaining)))
                    .font(.polar(12, weight: .medium).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
    }

    // MARK: Synopsis & Credits

    private func overviewSection(_ text: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(text)
                .font(.polar(14, weight: .regular))
                .lineSpacing(2)
                .foregroundStyle(PolarColors.ink.opacity(0.9))
                .lineLimit(expandOverview ? nil : 3)
            if text.count > 175 || text.contains("\n") {
                Button(
                    expandOverview
                        ? PolarL10n.string("apple_detail.less", defaultValue: "Less")
                        : PolarL10n.string("apple_detail.ellipsisMore", defaultValue: "… more")
                ) {
                    withAnimation(motionReduced ? nil : PolarMotion.quick) {
                        expandOverview.toggle()
                    }
                }
                .font(.polar(13, weight: .semibold))
                .foregroundStyle(PolarColors.inkSecondary)
                .padding(.top, 1)
                .contentShape(Rectangle().inset(by: -10))
                .sensoryFeedback(.impact(weight: .light), trigger: expandOverview)
            }
        }
    }

    @ViewBuilder
    private func creditsLines(includeWriters: Bool) -> some View {
        let cast = title?.cast ?? []
        let crew = title?.director ?? []
        let studios: [String] = if let animeStudios = animeDetails?.studios, !animeStudios.isEmpty {
            animeStudios
        } else {
            richInfo?.studios ?? []
        }
        let richPeople = richInfo?.people ?? []
        let richCrew = richInfo?.crew ?? []
        if !cast.isEmpty || !crew.isEmpty || !studios.isEmpty || !richPeople.isEmpty || !richCrew.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                if !studios.isEmpty {
                    creditLine(
                        PolarL10n.format(
                            "apple_detail.creditStudio",
                            defaultValue: "Studio: %1$@",
                            studios.prefix(3).joined(separator: ", ")
                        )
                    )
                }

                if !richPeople.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(L10n.Detail.cast)
                            .font(.polar(17, weight: .bold))
                            .foregroundStyle(PolarColors.ink)
                            .accessibilityAddTraits(.isHeader)

                        ScrollView(.horizontal, showsIndicators: false) {
                            LazyHStack(alignment: .top, spacing: 10) {
                                ForEach(Array(richPeople.prefix(18).enumerated()), id: \.offset) { _, person in
                                    personChip(person)
                                }
                            }
                        }
                        .polarImmediateScrollTouches()
                    }
                } else if !cast.isEmpty {
                    let shown = expandCast ? cast : Array(cast.prefix(3))
                    VStack(alignment: .leading, spacing: 2) {
                        creditLine(
                            PolarL10n.format(
                                "apple_detail.creditCast",
                                defaultValue: "Cast: %1$@",
                                shown.joined(separator: ", ")
                            )
                        )
                        if !expandCast && cast.count > 3 {
                            Button(PolarL10n.string("apple_detail.showFullCast", defaultValue: "Show full cast")) {
                                withAnimation(motionReduced ? nil : PolarMotion.quick) { expandCast = true }
                            }
                            .font(.polar(13, weight: .semibold))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .frame(minHeight: 44, alignment: .leading)
                            .contentShape(Rectangle())
                            .sensoryFeedback(.impact(weight: .light), trigger: expandCast)
                        }
                    }
                }

                if !richCrew.isEmpty {
                    let role = isSeries
                        ? (richCrew.count > 1
                            ? PolarL10n.string("apple_detail.roleCreators", defaultValue: "Creators")
                            : PolarL10n.string("apple_detail.roleCreator", defaultValue: "Creator"))
                        : (richCrew.count > 1
                            ? PolarL10n.string("apple_detail.roleDirectors", defaultValue: "Directors")
                            : PolarL10n.string("apple_detail.roleDirector", defaultValue: "Director"))
                    FlowLayout(spacing: 6) {
                        Text(PolarL10n.format("apple_detail.creditRoleLabel", defaultValue: "%1$@:", role))
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkTertiary)
                        ForEach(Array(richCrew.prefix(3).enumerated()), id: \.offset) { idx, member in
                            let suffix = idx < min(richCrew.count, 3) - 1 ? "," : ""
                            if let tmdbId = member.tmdbId {
                                Button {
                                    selectedPersonRef = PersonLookupRef(tmdbId: tmdbId, name: member.name)
                                } label: {
                                    Text("\(member.name)\(suffix)")
                                        .font(.polar(.caption, weight: .semibold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .underline()
                                        .padding(.horizontal, 2)
                                        .frame(minHeight: 44)
                                        .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                            } else {
                                Text("\(member.name)\(suffix)")
                                    .font(.polar(.caption))
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                        }
                    }
                } else if !crew.isEmpty {
                    let role = isSeries
                        ? (crew.count > 1
                            ? PolarL10n.string("apple_detail.roleCreators", defaultValue: "Creators")
                            : PolarL10n.string("apple_detail.roleCreator", defaultValue: "Creator"))
                        : (crew.count > 1
                            ? PolarL10n.string("apple_detail.roleDirectors", defaultValue: "Directors")
                            : PolarL10n.string("apple_detail.roleDirector", defaultValue: "Director"))
                    creditLine(
                        PolarL10n.format(
                            "apple_detail.creditRoleValue",
                            defaultValue: "%1$@: %2$@",
                            role,
                            crew.prefix(3).joined(separator: ", ")
                        )
                    )
                }

                if includeWriters, let writers = richInfo?.writers, !writers.isEmpty {
                    creditLine(
                        PolarL10n.format(
                            "apple_detail.creditWriters",
                            defaultValue: "Writers: %1$@",
                            writers.prefix(3).joined(separator: ", ")
                        )
                    )
                }
            }
        }
    }

    private func personChip(_ person: TitlePersonInfo) -> some View {
        let label = VStack(spacing: 5) {
            PortraitAvatarView(
                url: person.photo,
                size: 56,
                fallbackInitial: String(person.name.prefix(1)).uppercased()
            )

            Text(person.name)
                .font(.polar(11, weight: .semibold))
                .foregroundStyle(PolarColors.ink)
                .lineLimit(1)

            if let character = person.character, !character.isEmpty {
                Text(character)
                    .font(.polar(10))
                    .foregroundStyle(PolarColors.inkTertiary)
                    .lineLimit(1)
            }
        }
        .frame(width: 74)

        return Group {
            if let tmdbId = person.tmdbId {
                Button {
                    selectedPersonRef = PersonLookupRef(tmdbId: tmdbId, name: person.name)
                } label: {
                    label
                        .contentShape(Rectangle())
                }
                .buttonStyle(PolarCardPressStyle())
                .accessibilityLabel(
                    person.character.map {
                        PolarL10n.format("apple_detail.personAsCharacterAccessibility", defaultValue: "%1$@, as %2$@", person.name, $0)
                    } ?? person.name
                )
            } else {
                label
            }
        }
    }

    private func creditLine(_ text: String) -> some View {
        Text(text)
            .font(.polar(.caption))
            .foregroundStyle(PolarColors.inkTertiary)
            .lineLimit(expandCast ? nil : 2)
    }

    // MARK: Icon Action Row (5 equal-width actions, 24pt glyph, 10.5pt label, active/pressed -> accent)

    private var iconActionBar: some View {
        let saved = model.isSaved(card.id)
        let partyActive = model.watchParty.state != nil

        return HStack(spacing: 4) {
            actionGlyphButton(
                icon: saved ? "checkmark" : "plus",
                label: PolarL10n.string("apple_detail.myList", defaultValue: "My List"),
                active: saved
            ) {
                saveHaptic += 1
                model.toggleLibrary(card: activeCard)
            }
            .accessibilityIdentifier("detail.watchlist")
            .sensoryFeedback(.impact(flexibility: .soft), trigger: saveHaptic)

            actionGlyphButton(icon: "star", label: PolarL10n.string("apple_detail.rate", defaultValue: "Rate")) {
                showingRateSheet = true
            }

            actionGlyphButton(icon: "text.badge.plus", label: PolarL10n.string("apple_detail.playlist", defaultValue: "Playlist")) {
                showingPlaylistPicker = true
            }

            if !isSeries {
                actionGlyphButton(
                    icon: movieIsWatched ? "checkmark.circle.fill" : "checkmark.circle",
                    label: PolarL10n.string("apple_detail.watched", defaultValue: "Watched"),
                    active: movieIsWatched
                ) {
                    toggleMovieWatched()
                }
            } else {
                actionGlyphButton(
                    icon: "square.stack.3d.up",
                    label: L10n.Player.sources,
                    disabled: isPrimaryActionBlocked
                ) {
                    sourceSheetDownloadOnly = false
                    sourceSheet = makePrimarySourceRequest()
                }
            }

            Menu {
                Button {
                    showingWatchParty = true
                } label: {
                    Label(
                        partyActive
                            ? PolarL10n.string("apple_detail.watchPartyActive", defaultValue: "Watch Party (Active)")
                            : L10n.Social.watchParty,
                        systemImage: partyActive ? "person.2.fill" : "person.2"
                    )
                }
                .disabled(isPrimaryActionBlocked && !partyActive)

                if !isSeries {
                    Button {
                        sourceSheetDownloadOnly = false
                        sourceSheet = makePrimarySourceRequest()
                    } label: {
                        Label(PolarL10n.string("apple_detail.chooseSource", defaultValue: "Choose Source"), systemImage: "square.stack.3d.up")
                    }
                    .disabled(isPrimaryActionBlocked)
                }

                if hasTrailerAction {
                    Button {
                        if let trailer {
                            fullTrailerSheet = FullTrailerSheetItem(trailer: trailer)
                        } else if let ytId = richInfo?.trailerYtId,
                                  let url = URL(string: "https://www.youtube.com/watch?v=\(ytId)") {
                            openURL(url)
                        }
                    } label: {
                        Label(PolarL10n.string("apple_detail.watchTrailer", defaultValue: "Watch Trailer"), systemImage: "play.rectangle")
                    }
                }

                let batch = activeDownloadBatch
                if isSeries && !batch.episodes.isEmpty {
                    if batchDownloading {
                        Button(role: .destructive) {
                            seasonDownloadTask?.cancel()
                            seasonDownloadTask = nil
                            batchDownloading = false
                        } label: {
                            Label(
                                PolarL10n.format("apple_detail.stopDownloadingTarget", defaultValue: "Stop Downloading %1$@", batch.label),
                                systemImage: "stop.circle"
                            )
                        }
                    } else {
                        Button {
                            startSeasonDownload()
                        } label: {
                            Label(
                                PolarL10n.format("apple_detail.downloadTarget", defaultValue: "Download %1$@", batch.label),
                                systemImage: "arrow.down.to.line"
                            )
                        }
                        .disabled(isPrimaryActionBlocked)
                    }
                }

                Divider()

                ShareLink(item: shareItem) {
                    Label(PolarL10n.string("apple_detail.share", defaultValue: "Share"), systemImage: "square.and.arrow.up")
                }
            } label: {
                VStack(spacing: 6) {
                    Image(systemName: "ellipsis")
                        .font(.system(size: 24, weight: .regular))
                        .foregroundStyle(PolarColors.ink)
                        .frame(height: 28)
                        .overlay(alignment: .topTrailing) {
                            if partyActive {
                                Circle()
                                    .fill(PolarColors.good)
                                    .frame(width: 7, height: 7)
                                    .overlay(
                                        Circle()
                                            .strokeBorder(PolarColors.titlePage, lineWidth: 1.5)
                                    )
                                    .offset(x: 4, y: 1)
                            }
                        }
                    Text(PolarL10n.string("apple_detail.more", defaultValue: "More"))
                        .font(.polar(10.5, weight: .medium))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)
                }
                .frame(maxWidth: .infinity, minHeight: 54)
                .padding(.vertical, 4)
                .contentShape(Rectangle())
            }
            .frame(maxWidth: .infinity)
            .accessibilityLabel(
                partyActive
                    ? PolarL10n.string("apple_detail.moreActionsWatchPartyActiveAccessibility", defaultValue: "More actions, Watch Party active")
                    : PolarL10n.string("apple_detail.moreActionsAccessibility", defaultValue: "More actions")
            )
        }
        .frame(maxWidth: .infinity)
    }

    private func actionGlyphButton(
        icon: String,
        label: String,
        active: Bool = false,
        disabled: Bool = false,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            DetailActionIconContent(icon: icon, label: label, active: active)
        }
        .buttonStyle(DetailActionIconButtonStyle(active: active))
        .frame(maxWidth: .infinity)
        .disabled(disabled)
        .opacity(disabled ? 0.42 : 1)
    }

    // MARK: Sticky Text Tabs (`#20` Sec 5: 15pt Medium ink3/ink, 2pt underline sliding 240ms)

    private func tabsBar(underlineNamespace: Namespace.ID) -> some View {
        VStack(spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 24) {
                    ForEach(availableTabs) { tab in
                        let isSelected = shownTab == tab
                        Button {
                            guard tab != shownTab else { return }
                            tabEdge = PolarMotion.edge(from: shownTab, to: tab, in: availableTabs)
                            let tabAnim = motionReduced
                                ? PolarMotion.reduced
                                : Animation.timingCurve(0.23, 1, 0.32, 1, duration: 0.24)
                            withAnimation(tabAnim) {
                                selectedTab = tab
                            }
                        } label: {
                            VStack(spacing: 10) {
                                Text(tab.localizedLabel)
                                    .font(.polar(15, weight: .medium))
                                    .foregroundStyle(isSelected ? PolarColors.ink : PolarColors.inkTertiary)
                                    .padding(.top, 10)

                                Color.clear
                                    .frame(height: 2)
                                    .overlay {
                                        if isSelected {
                                            Capsule()
                                                .fill(accent)
                                                .matchedGeometryEffect(id: "underline", in: underlineNamespace)
                                        }
                                    }
                            }
                            .frame(minHeight: 44)
                            .fixedSize(horizontal: true, vertical: false)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .sensoryFeedback(.selection, trigger: isSelected) { _, now in now }
                        .accessibilityAddTraits(isSelected ? .isSelected : [])
                    }
                }
            }
            .polarImmediateScrollTouches()
            .scrollBounceBehavior(.basedOnSize, axes: .horizontal)

            Rectangle()
                .fill(PolarColors.hairline)
                .frame(height: 0.5)
        }
    }

    @ViewBuilder
    private var tabBody: some View {
        switch shownTab {
        case .episodes:
            if isSeries {
                let showingEpisodesSkeleton = title == nil && loadingMeta
                ZStack(alignment: .topLeading) {
                    if showingEpisodesSkeleton {
                        VStack(spacing: 12) {
                            ForEach(0..<3, id: \.self) { idx in
                                PolarSkeleton(cornerRadius: 0, staggerIndex: idx)
                                    .frame(height: 82)
                            }
                        }
                        .transition(.opacity)
                    } else {
                        TitleEpisodesSection(
                            card: activeCard,
                            seasons: cachedSeasons,
                            selectedSeason: $selectedSeason,
                            episodes: cachedIsContinuousAnime ? [] : seasonEpisodes,
                            progress: progressByVideo,
                            flags: cachedIsContinuousAnime ? (continuousFlags ?? EpisodeFlagSet()) : (flagsBySeason[selectedSeason] ?? EpisodeFlagSet()),
                            flagsBySeason: flagsBySeason,
                            onEnsureSeasonFlags: { neededSeasons in
                                Task {
                                    for season in neededSeasons where flagsBySeason[season] == nil {
                                        await loadFlags(for: season)
                                    }
                                }
                            },
                            ratings: cachedRatingsByKey,
                            runtime: runtimeLabel,
                            runtimeSeconds: estimatedRuntimeSeconds,
                            upNextId: playTarget?.videoId,
                            isAnime: isAnime,
                            allEpisodes: title?.episodes ?? [],
                            onShowRatings: hasRatingsGrid ? { showingRatings = true } : nil,
                            model: model,
                            onPlay: openEpisode,
                            onChooseSource: chooseSourceForEpisode,
                            onDownload: downloadEpisode,
                            onToggleWatched: toggleEpisodeWatched,
                            onMarkSeasonWatched: markSeasonWatched,
                            onMarkSeasonUnwatched: markSeasonUnwatched,
                            episodeOrderOptions: episodeOrderOptions,
                            activeOrderResult: activeOrderResult,
                            onSelectEpisodeOrder: { groupId in
                                startSelectEpisodeOrder(groupId)
                            },
                            isContinuousAnime: cachedIsContinuousAnime,
                            useAbsoluteFlags: cachedIsContinuousAnime,
                            selectedChunkId: $selectedChunkId,
                            precomputedChunks: cachedIsContinuousAnime ? cachedContinuousChunks : nil
                        )
                        .transition(.opacity)
                    }
                }
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: motionReduced), value: showingEpisodesSkeleton)
            }
        case .collection:
            collectionGrid
        case .moreLikeThis:
            moreLikeThisGrid
        case .details:
            AnimeDetailsPanel(
                anime: anime,
                details: animeDetails,
                title: title,
                showAllTags: animeSpoilerTags,
                loading: loadingMeta && animeDetails == nil
            )
        case .trailers:
            trailersTabContent
        }
    }

    private var adaptivePosterColumns: [GridItem] {
        [GridItem(.adaptive(minimum: isRegular ? 140 : 104), spacing: isRegular ? 14 : 10)]
    }

    @ViewBuilder
    private var collectionGrid: some View {
        let cols = adaptivePosterColumns
        let items = collectionCards.filter { $0.id != card.id }
        VStack(alignment: .leading, spacing: 10) {
            if let colName = richInfo?.collection?.name, !colName.isEmpty {
                Text(colName)
                    .polarText(.section)
                    .foregroundStyle(PolarColors.ink)
            }
            let showingCollectionSkeleton = items.isEmpty && loadingMeta
            ZStack(alignment: .topLeading) {
                if showingCollectionSkeleton {
                    LazyVGrid(columns: cols, spacing: isRegular ? 14 : 10) {
                        ForEach(0..<6, id: \.self) { idx in
                            PolarSkeleton(cornerRadius: 0, staggerIndex: idx)
                                .aspectRatio(2.0 / 3.0, contentMode: .fit)
                        }
                    }
                    .transition(.opacity)
                } else if items.isEmpty {
                    PolarEmptyState(
                        icon: "square.stack.3d.down.right",
                        title: PolarL10n.string("apple_detail.noOtherCollectionTitlesTitle", defaultValue: "No Other Titles in Collection"),
                        message: PolarL10n.string(
                            "apple_detail.noOtherCollectionTitlesMessage",
                            defaultValue: "Additional entries in this collection will appear here when available."
                        ),
                        compact: true
                    )
                    .transition(.opacity)
                } else {
                    LazyVGrid(columns: cols, spacing: isRegular ? 14 : 10) {
                        ForEach(items, id: \.id) { item in
                            Button {
                                if inDrawer { drawer?.push(card: item) } else { drawer?.open(card: item) }
                            } label: {
                                PolarImage(url: item.poster ?? item.background, maxPixelSize: 340)
                                    .aspectRatio(2.0 / 3.0, contentMode: .fill)
                                    .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                                    .overlay(
                                        RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                                            .strokeBorder(PolarColors.ink.opacity(0.07), lineWidth: 0.5)
                                    )
                            }
                            .buttonStyle(PosterPressStyle())
                            #if os(iOS)
                            .hoverEffect(.highlight)
                            #endif
                            .accessibilityLabel(item.name)
                        }
                    }
                    .transition(.opacity)
                }
            }
            .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: motionReduced), value: showingCollectionSkeleton)
        }
    }

    @ViewBuilder
    private var trailersTabContent: some View {
        let cols = [GridItem(.adaptive(minimum: 270), spacing: 14, alignment: .top)]
        LazyVGrid(columns: cols, alignment: .leading, spacing: 14) {
            if let trailer {
                Button {
                    fullTrailerSheet = FullTrailerSheetItem(trailer: trailer)
                } label: {
                    VStack(alignment: .leading, spacing: 8) {
                        ZStack {
                            PolarImage(url: headerArt, fallbackURL: headerArtFallback, maxPixelSize: 800)
                                .aspectRatio(16.0 / 9.0, contentMode: .fill)
                                .clipShape(RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))

                            Circle()
                                .fill(Color.black.opacity(0.55))
                                .frame(width: 52, height: 52)
                                .overlay(
                                    Image(systemName: "play.fill")
                                        .font(.polar(20, weight: .bold))
                                        .foregroundStyle(PolarColors.onArtworkInk)
                                        .offset(x: 2)
                                )
                                .overlay(Circle().strokeBorder(PolarColors.onArtworkInk.opacity(0.85), lineWidth: 1.5))

                            if !trailer.quality.isEmpty {
                                Text(trailer.quality)
                                    .font(.polar(11, weight: .bold))
                                    .foregroundStyle(PolarColors.onArtworkInk)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 3)
                                    .background(Color.black.opacity(0.65), in: Capsule())
                                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                                    .padding(10)
                            }
                        }

                        Text(
                            trailer.name.isEmpty
                                ? PolarL10n.format("apple_detail.trailerForTitle", defaultValue: "Trailer: %1$@", displayedTitle)
                                : trailer.name
                        )
                            .polarText(.headline)
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                    }
                }
                .buttonStyle(PosterPressStyle())
            } else if let ytId = richInfo?.trailerYtId, !ytId.isEmpty {
                extraVideoCard(
                    name: PolarL10n.format("apple_detail.trailerForTitle", defaultValue: "Trailer: %1$@", displayedTitle),
                    kind: L10n.Detail.trailer,
                    ytKey: ytId,
                    fallbackArt: headerArt
                )
            }

            if let extras = richInfo?.extras, !extras.isEmpty {
                ForEach(extras.prefix(12), id: \.key) { extra in
                    extraVideoCard(
                        name: extra.name,
                        kind: Self.extraKindLabel(extra.kind),
                        ytKey: extra.key,
                        fallbackArt: nil
                    )
                }
            }
        }
    }

    private static func extraKindLabel(_ raw: String) -> String {
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "trailer": return L10n.Detail.trailer
        case "teaser": return PolarL10n.string("apple_detail.extraKindTeaser", defaultValue: "Teaser")
        case "clip": return PolarL10n.string("apple_detail.extraKindClip", defaultValue: "Clip")
        case "behind the scenes": return PolarL10n.string("apple_detail.extraKindBehindTheScenes", defaultValue: "Behind the Scenes")
        case "featurette": return PolarL10n.string("apple_detail.extraKindFeaturette", defaultValue: "Featurette")
        case "bloopers": return PolarL10n.string("apple_detail.extraKindBloopers", defaultValue: "Bloopers")
        default: return raw
        }
    }

    private func extraVideoCard(name: String, kind: String, ytKey: String, fallbackArt: String?) -> some View {
        Button {
            if let url = URL(string: "https://www.youtube.com/watch?v=\(ytKey)") {
                openURL(url)
            }
        } label: {
            VStack(alignment: .leading, spacing: 7) {
                ZStack {
                    PolarImage(
                        url: fallbackArt ?? "https://i.ytimg.com/vi/\(ytKey)/hqdefault.jpg",
                        fallbackURL: headerArtFallback,
                        maxPixelSize: 640
                    )
                    .aspectRatio(16.0 / 9.0, contentMode: .fill)
                    .clipShape(RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))

                    Circle()
                        .fill(Color.black.opacity(0.55))
                        .frame(width: 48, height: 48)
                        .overlay(
                            Image(systemName: "play.fill")
                                .font(.polar(18, weight: .bold))
                                .foregroundStyle(PolarColors.onArtworkInk)
                                .offset(x: 2)
                        )
                        .overlay(Circle().strokeBorder(PolarColors.onArtworkInk.opacity(0.85), lineWidth: 1.5))

                    Text(kind)
                        .font(.polar(11, weight: .bold))
                        .foregroundStyle(PolarColors.onArtworkInk)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Color.black.opacity(0.65), in: Capsule())
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                        .padding(10)
                }

                Text(name)
                    .polarText(.headline)
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
            }
        }
        .buttonStyle(PosterPressStyle())
    }

    // MARK: Episode Launch Actions (`#19` P0.1 & P0.2)

    private func makeEpisodeSourceRequest(_ ep: Episode, autoStart: Bool) -> SourceSheetRequest {
        let code = episodeDisplayCode(season: ep.season, episode: ep.episode, videoId: ep.id)
        let epResume = progressByVideo[ep.id]
        let resumeAt = resumablePosition(for: epResume)
        return SourceSheetRequest(
            card: activeCard,
            videoId: ep.id,
            subtitle: ep.title.isEmpty ? code : "\(code) · \(ep.title)",
            season: ep.season,
            episode: ep.episode,
            episodeTitle: ep.title,
            resumeAt: resumeAt,
            runtimeSec: estimatedRuntimeSeconds,
            episodes: title?.episodes ?? [],
            isAnime: isAnime,
            autoStart: autoStart,
            fillerEpisodeIDs: resolvedFillerEpisodeIDs
        )
    }

    private func openEpisode(_ ep: Episode) {
        guard isViewingAllowed else { return }
        let epResume = progressByVideo[ep.id]
        let resumeAt = resumablePosition(for: epResume)
        let resuming = isResumable(epResume)
        if let offline = model.downloadForVideo(ep.id), offline.state == .done {
            offlinePlayback = offline.asPlaybackRequest(
                resumeAt: resumeAt,
                episodes: title?.episodes ?? [],
                isAnime: isAnime,
                runtimeSec: estimatedRuntimeSeconds,
                fillerEpisodeIDs: resolvedFillerEpisodeIDs
            )
        } else {
            sourceSheetDownloadOnly = false
            sourceSheet = makeEpisodeSourceRequest(ep, autoStart: model.settings.autoPickSource || resuming)
        }
    }

    private func chooseSourceForEpisode(_ ep: Episode) {
        guard isViewingAllowed else { return }
        sourceSheetDownloadOnly = false
        sourceSheet = makeEpisodeSourceRequest(ep, autoStart: false)
    }

    private func downloadEpisode(_ ep: Episode) {
        guard isViewingAllowed else { return }
        sourceSheetDownloadOnly = true
        sourceSheet = makeEpisodeSourceRequest(ep, autoStart: false)
    }

    // MARK: Watched State Actions + 7s Undo Toast (`#19` P0.3, `#33`)

    private func toggleMovieWatched() {
        let prior = progressByVideo[card.id]
        if movieIsWatched {
            let snapshots = model.markEpisodesUnwatched([card.id])
            polarToast?.showUndo(
                PolarL10n.string("apple_detail.markedUnwatched", defaultValue: "Marked as unwatched"),
                actionTitle: PolarL10n.string("apple_detail.undo", defaultValue: "Undo"),
                duration: 7.0
            ) {
                model.restoreResumes(snapshots)
                scheduleProgressRefresh()
            }
        } else {
            let dur = estimatedRuntimeSeconds ?? 5400
            let resume = Resume(
                metaId: card.id,
                videoId: card.id,
                kind: activeCard.kind,
                name: activeCard.name,
                poster: activeCard.poster,
                background: activeCard.background,
                season: nil,
                episode: nil,
                episodeTitle: nil,
                position: dur,
                duration: dur,
                streamJson: prior?.streamJson ?? "{}",
                updatedAt: UInt64(Date().timeIntervalSince1970 * 1000)
            )
            let undoSnapshot: [Resume] = prior.map { [$0] } ?? [
                Resume(
                    metaId: card.id,
                    videoId: card.id,
                    kind: activeCard.kind,
                    name: activeCard.name,
                    poster: activeCard.poster,
                    background: activeCard.background,
                    season: nil,
                    episode: nil,
                    episodeTitle: nil,
                    position: 0,
                    duration: 0,
                    streamJson: "",
                    updatedAt: 0
                )
            ]
            model.markWatched(resume: resume)
            polarToast?.showUndo(
                PolarL10n.string("apple_detail.markedWatched", defaultValue: "Marked as watched"),
                actionTitle: PolarL10n.string("apple_detail.undo", defaultValue: "Undo"),
                duration: 7.0
            ) {
                model.restoreResumes(undoSnapshot)
                scheduleProgressRefresh()
            }
        }
        scheduleProgressRefresh()
    }

    private func toggleEpisodeWatched(_ ep: Episode, watched: Bool) {
        if watched {
            let snapshots = model.markEpisodesWatched(episodes: [ep], card: activeCard, runtimeSec: estimatedRuntimeSeconds)
            let code = episodeDisplayCode(season: ep.season, episode: ep.episode, videoId: ep.id)
            polarToast?.showUndo(
                PolarL10n.format("apple_detail.markedCodeWatched", defaultValue: "Marked %1$@ as watched", code),
                actionTitle: PolarL10n.string("apple_detail.undo", defaultValue: "Undo"),
                duration: 7.0
            ) {
                model.restoreResumes(snapshots)
                scheduleProgressRefresh()
            }
        } else {
            let snapshots = model.markEpisodesUnwatched([ep.id])
            let code = episodeDisplayCode(season: ep.season, episode: ep.episode, videoId: ep.id)
            polarToast?.showUndo(
                PolarL10n.format("apple_detail.markedCodeUnwatched", defaultValue: "Marked %1$@ as unwatched", code),
                actionTitle: PolarL10n.string("apple_detail.undo", defaultValue: "Undo"),
                duration: 7.0
            ) {
                model.restoreResumes(snapshots)
                scheduleProgressRefresh()
            }
        }
        scheduleProgressRefresh()
    }

    private func markSeasonWatched(_ eps: [Episode]) {
        guard !eps.isEmpty else { return }
        let snapshots = model.markEpisodesWatched(
            episodes: eps,
            card: activeCard,
            runtimeSec: estimatedRuntimeSeconds
        )
        let count = eps.count
        polarToast?.showUndo(
            PolarL10n.format("apple_detail.markedEpisodesWatched", defaultValue: "Marked %1$lld episodes as watched", Int64(count)),
            tone: .success,
            icon: "checkmark.circle.fill",
            actionTitle: PolarL10n.string("apple_detail.undo", defaultValue: "Undo"),
            duration: 7.0
        ) {
            model.restoreResumes(snapshots)
            scheduleProgressRefresh()
        }
        scheduleProgressRefresh()
    }

    private func markSeasonUnwatched(_ eps: [Episode]) {
        guard !eps.isEmpty else { return }
        let snapshots = model.markEpisodesUnwatched(eps.map(\.id))
        let count = eps.count
        polarToast?.showUndo(
            PolarL10n.format("apple_detail.markedEpisodesUnwatched", defaultValue: "Marked %1$lld episodes as unwatched", Int64(count)),
            tone: .info,
            icon: "arrow.uturn.backward.circle.fill",
            actionTitle: PolarL10n.string("apple_detail.undo", defaultValue: "Undo"),
            duration: 7.0
        ) {
            model.restoreResumes(snapshots)
            scheduleProgressRefresh()
        }
        scheduleProgressRefresh()
    }

    // MARK: More Like This

    private var moreLikeThisGrid: some View {
        let cols = adaptivePosterColumns
        let items = related.filter { $0.id != card.id }
        let showingRelatedSkeleton = items.isEmpty && loadingMeta
        return ZStack(alignment: .topLeading) {
            if showingRelatedSkeleton {
                LazyVGrid(columns: cols, spacing: isRegular ? 14 : 10) {
                    ForEach(0..<9, id: \.self) { idx in
                        PolarSkeleton(cornerRadius: 0, staggerIndex: idx)
                            .aspectRatio(2.0 / 3.0, contentMode: .fit)
                    }
                }
                .transition(.opacity)
            } else if items.isEmpty {
                PolarEmptyState(
                    icon: "sparkles.tv",
                    title: PolarL10n.string("apple_detail.nothingSimilarTitle", defaultValue: "Nothing Similar Yet"),
                    message: PolarL10n.string(
                        "apple_detail.nothingSimilarMessage",
                        defaultValue: "Recommendations will appear here once catalog metadata is available."
                    ),
                    compact: true
                )
                .transition(.opacity)
            } else {
                LazyVGrid(columns: cols, spacing: isRegular ? 14 : 10) {
                    ForEach(items.prefix(18), id: \.id) { item in
                        Button {
                            if inDrawer {
                                drawer?.push(card: item)
                            } else {
                                drawer?.open(card: item)
                            }
                        } label: {
                            PolarImage(url: item.poster ?? item.background, maxPixelSize: 340)
                                .aspectRatio(2.0 / 3.0, contentMode: .fill)
                                .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                                        .strokeBorder(PolarColors.ink.opacity(0.07), lineWidth: 0.5)
                                )
                        }
                        .buttonStyle(PosterPressStyle())
                        #if os(iOS)
                        .hoverEffect(.highlight)
                        #endif
                        .contextMenu {
                            Button {
                                if inDrawer { drawer?.push(card: item) } else { drawer?.open(card: item) }
                            } label: {
                                Label(PolarL10n.string("apple_detail.openTitle", defaultValue: "Open Title"), systemImage: "info.circle")
                            }
                            Button {
                                model.toggleLibrary(card: item)
                            } label: {
                                Label(
                                    model.isSaved(item.id)
                                        ? PolarL10n.string("apple_detail.removeFromMyList", defaultValue: "Remove from My List")
                                        : PolarL10n.string("apple_detail.addToMyList", defaultValue: "Add to My List"),
                                    systemImage: model.isSaved(item.id) ? "bookmark.slash" : "bookmark"
                                )
                            }
                        }
                        .accessibilityLabel(item.name)
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: motionReduced), value: showingRelatedSkeleton)
    }

    // MARK: Loading & Backdrop Trailer (`#19` P0.5, P1.10, P1.11)

    private nonisolated static func loadLocalProgressAndMovieTarget(
        client: PolarClient,
        metaId: String,
        isMovie: Bool
    ) async -> (progressByVideo: [String: Resume], movieTarget: PlayTargetInfo?) {
        let work = Task.detached(priority: .userInitiated) { () -> ([String: Resume], PlayTargetInfo?) in
            let localProgress = client.progressFor(metaId: metaId)
            let map = Dictionary(localProgress.map { ($0.videoId, $0) }, uniquingKeysWith: { a, _ in a })
            let target = isMovie ? client.playTargetForMovie(metaId: metaId) : nil
            return (map, target)
        }
        return await withTaskCancellationHandler {
            await work.value
        } onCancel: {
            work.cancel()
        }
    }

    private nonisolated static func loadMoviePlayTarget(
        client: PolarClient,
        metaId: String
    ) async -> PlayTargetInfo {
        let work = Task.detached(priority: .userInitiated) { () -> PlayTargetInfo in
            client.playTargetForMovie(metaId: metaId)
        }
        return await withTaskCancellationHandler {
            await work.value
        } onCancel: {
            work.cancel()
        }
    }

    private func fallbackSeriesPlayTarget(in episodes: [Episode]) -> PlayTargetInfo? {
        guard !episodes.isEmpty else { return nil }
        let regular = episodes
            .filter { $0.season > 0 }
            .sorted { ($0.season, $0.episode) < ($1.season, $1.episode) }
        let chosen: Episode?
        if let hint = anime?.seasonHint, hint > 0,
           let hinted = regular.first(where: { $0.season == hint }) {
            chosen = hinted
        } else {
            chosen = regular.first ?? episodes.sorted { ($0.season, $0.episode) < ($1.season, $1.episode) }.first
        }
        guard let ep = chosen else { return nil }
        let epResume = progressByVideo[ep.id]
        let resumable = isResumable(epResume)
        let code = "S\(ep.season):E\(ep.episode)"
        return PlayTargetInfo(
            videoId: ep.id,
            season: ep.season,
            episode: ep.episode,
            episodeTitle: ep.title.isEmpty ? nil : ep.title,
            resumeAt: resumable ? epResume?.position : nil,
            kind: resumable ? .resume : .start,
            label: resumable
                ? PolarL10n.format("apple_detail.resumeCode", defaultValue: "Resume %1$@", code)
                : PolarL10n.format("apple_detail.playCode", defaultValue: "Play %1$@", code)
        )
    }

    private func refreshProgressAndPlayTarget() async {
        guard !isClosing, !isDisappeared, let client = model.client else { return }
        let isMovie = activeCard.kind != "series"
        let localSnapshot = await Self.loadLocalProgressAndMovieTarget(
            client: client,
            metaId: card.id,
            isMovie: isMovie
        )
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        progressByVideo = localSnapshot.progressByVideo
        if isMovie {
            playTarget = localSnapshot.movieTarget
        } else if let target = try? await client.playTargetForSeries(metaId: card.id) {
            guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
            playTarget = alignPlayTargetForSeasonHint(target, episodes: title?.episodes ?? [])
        } else if playTarget == nil, let episodes = title?.episodes, !episodes.isEmpty {
            playTarget = fallbackSeriesPlayTarget(in: episodes)
        }
    }

    /// Aligns primary Play target on unstarted anime cards opened from a specific season card (`#19` P1.10).
    private func alignPlayTargetForSeasonHint(_ target: PlayTargetInfo, episodes: [Episode]) -> PlayTargetInfo {
        guard target.kind == .start,
              let hint = anime?.seasonHint,
              hint > 0,
              let firstEp = episodes
                .filter({ $0.season == hint })
                .sorted(by: { $0.episode < $1.episode })
                .first else {
            return target
        }
        return PlayTargetInfo(
            videoId: firstEp.id,
            season: firstEp.season,
            episode: firstEp.episode,
            episodeTitle: firstEp.title.isEmpty ? nil : firstEp.title,
            resumeAt: nil,
            kind: .start,
            label: PolarL10n.format("apple_detail.playCode", defaultValue: "Play %1$@", "S\(firstEp.season):E\(firstEp.episode)")
        )
    }

    /// Focuses an explicit deep-linked episode/season from `TitleDrawerEntry` (`#11` P1.8, `#30`).
    private func focusedDeepLinkEpisode(in episodes: [Episode]) -> Episode? {
        if let vid = initialVideoId, !vid.isEmpty,
           let match = episodes.first(where: { $0.id == vid }) {
            return match
        }
        if let s = initialSeason, s >= 0 {
            let targetSeason = UInt32(s)
            if let e = initialEpisode, e >= 0,
               let match = episodes.first(where: { $0.season == targetSeason && $0.episode == UInt32(e) }) {
                return match
            }
            if let firstInSeason = episodes
                .filter({ $0.season == targetSeason })
                .sorted(by: { $0.episode < $1.episode })
                .first {
                return firstInSeason
            }
        }
        return nil
    }

    private nonisolated static func fetchMetaWithFallback(
        client: PolarClient,
        kind: String,
        id: String
    ) async -> (rich: TitleRichInfo?, meta: Title?, error: String?) {
        do {
            let rich = try await client.metaRich(kind: kind, id: id)
            return (rich, rich.title, nil)
        } catch {
            do {
                let meta = try await client.meta(kind: kind, id: id)
                return (nil, meta, nil)
            } catch {
                return (nil, nil, Task.isCancelled ? nil : error.localizedDescription)
            }
        }
    }

    private func loadDetails(preserveLoadedTitle: Bool = false) async {
        guard let client = model.client else { return }
        didFinishFullDetailLoad = false
        if !preserveLoadedTitle {
            loadingMeta = true
            metaError = nil
            inlineNotice = nil
            activeOrderResult = nil
            episodeOrderTask?.cancel()
            episodeOrderTask = nil
            flagsBySeason = [:]
            continuousFlags = nil
            loadingFlagSeasons.removeAll()
            backdropTrailerFailed = false
            if card.kind == "series" {
                playTarget = nil
            }
        }

        // Start ALL async network + off-main local SQLite tasks immediately on appear
        // (before the drawer settle animation finishes) so metadata & episodes arrive without waiting.
        let cardId = card.id
        let cardKind = card.kind
        let immediateImdbId: String? = cardId.hasPrefix("tt") ? cardId : nil

        async let localSnapshotTask = Self.loadLocalProgressAndMovieTarget(
            client: client,
            metaId: cardId,
            isMovie: cardKind != "series"
        )
        async let metaResultTask = Self.fetchMetaWithFallback(client: client, kind: cardKind, id: cardId)
        async let identityTask = client.animeShowInfo(id: cardId)
        async let relatedTask = try? client.recommend(kind: cardKind, id: cardId)
        async let earlyRatingsTask = Self.fetchRatings(client, imdbId: immediateImdbId, kind: cardKind)
        async let earlyEpisodeRatingsTask = Self.fetchEpisodeRatings(client, imdbId: cardKind == "series" ? immediateImdbId : nil)
        async let earlyTrailerTask = Self.fetchTrailer(client, imdbId: immediateImdbId)
        async let earlyOrdersTask = Self.fetchEpisodeOrders(client, imdbId: cardKind == "series" ? immediateImdbId : nil)

        let localSnapshot = await localSnapshotTask
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        progressByVideo = localSnapshot.progressByVideo
        if let movieTarget = localSnapshot.movieTarget {
            playTarget = movieTarget
        }

        let metaResult = await metaResultTask
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        let loadedRich = metaResult.rich ?? (preserveLoadedTitle ? richInfo : nil)
        let loadedMeta = metaResult.meta ?? (preserveLoadedTitle ? title : nil)
        if let err = metaResult.error, loadedMeta == nil {
            metaError = err
        }
        richInfo = loadedRich

        // Await anime identity BEFORE exposing `title` so continuous long-running anime
        // render as 100-episode chunks on frame 1 without flashing seasons.
        let identity = await identityTask
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }

        let resolvedKind = loadedMeta?.card.kind ?? card.kind
        let resolvedIsSeries = resolvedKind == "series"
        let resolvedIsAnime = anime != nil || identity.isAnime

        let derived: DerivedEpisodeCaches
        if let loadedMeta, resolvedIsSeries {
            let episodes = loadedMeta.episodes
            let animeSeasons = identity.seasons
            let derivedWork = Task.detached(priority: .userInitiated) {
                Self.buildDerivedEpisodeCaches(
                    episodes: episodes,
                    isAnime: resolvedIsAnime,
                    animeSeasons: animeSeasons
                )
            }
            async let targetTask = try? client.playTargetForSeries(metaId: card.id)

            derived = await withTaskCancellationHandler {
                await derivedWork.value
            } onCancel: {
                derivedWork.cancel()
            }
            let target = await targetTask
            guard !Task.isCancelled, !isClosing, !isDisappeared else { return }

            let chunks = derived.isContinuousAnime ? derived.continuousChunks : nil
            let deepLinked = focusedDeepLinkEpisode(in: loadedMeta.episodes)
            let fallbackSeason = loadedMeta.episodes.first(where: { $0.season > 0 })?.season ?? loadedMeta.episodes.first?.season

            if !preserveLoadedTitle || playTarget == nil {
                if let target {
                    if let deepLinked {
                        selectedSeason = deepLinked.season
                        if let chunks {
                            selectedChunkId = chunks.groupOf[deepLinked.id] ?? chunks.groups.first?.id ?? 1
                        }
                        if initialEpisode != nil || (initialVideoId?.isEmpty == false) {
                            let epResume = progressByVideo[deepLinked.id]
                            let resumable = isResumable(epResume)
                            let code = "S\(deepLinked.season):E\(deepLinked.episode)"
                            playTarget = PlayTargetInfo(
                                videoId: deepLinked.id,
                                season: deepLinked.season,
                                episode: deepLinked.episode,
                                episodeTitle: deepLinked.title.isEmpty ? nil : deepLinked.title,
                                resumeAt: resumable ? epResume?.position : nil,
                                kind: resumable ? .resume : .start,
                                label: resumable
                                    ? PolarL10n.format("apple_detail.resumeCode", defaultValue: "Resume %1$@", code)
                                    : PolarL10n.format("apple_detail.playCode", defaultValue: "Play %1$@", code)
                            )
                        } else {
                            playTarget = alignPlayTargetForSeasonHint(target, episodes: loadedMeta.episodes)
                        }
                    } else {
                        let alignedTarget = alignPlayTargetForSeasonHint(target, episodes: loadedMeta.episodes)
                        playTarget = alignedTarget
                        if let chunks {
                            selectedChunkId = chunks.groupOf[alignedTarget.videoId] ?? chunks.groups.first?.id ?? 1
                        }
                        if let targetSeason = alignedTarget.season {
                            selectedSeason = targetSeason
                        } else if let fallbackSeason {
                            selectedSeason = fallbackSeason
                        }
                    }
                } else if let deepLinked {
                    selectedSeason = deepLinked.season
                    if let chunks {
                        selectedChunkId = chunks.groupOf[deepLinked.id] ?? chunks.groups.first?.id ?? 1
                    }
                    let epResume = progressByVideo[deepLinked.id]
                    let resumable = isResumable(epResume)
                    let code = "S\(deepLinked.season):E\(deepLinked.episode)"
                    playTarget = PlayTargetInfo(
                        videoId: deepLinked.id,
                        season: deepLinked.season,
                        episode: deepLinked.episode,
                        episodeTitle: deepLinked.title.isEmpty ? nil : deepLinked.title,
                        resumeAt: resumable ? epResume?.position : nil,
                        kind: resumable ? .resume : .start,
                        label: resumable
                            ? PolarL10n.format("apple_detail.resumeCode", defaultValue: "Resume %1$@", code)
                            : PolarL10n.format("apple_detail.playCode", defaultValue: "Play %1$@", code)
                    )
                } else if let fallbackTarget = fallbackSeriesPlayTarget(in: loadedMeta.episodes) {
                    playTarget = fallbackTarget
                    if let chunks {
                        selectedChunkId = chunks.groupOf[fallbackTarget.videoId] ?? chunks.groups.first?.id ?? 1
                    }
                    if let targetSeason = fallbackTarget.season {
                        selectedSeason = targetSeason
                    } else if let fallbackSeason {
                        selectedSeason = fallbackSeason
                    }
                } else {
                    if let chunks {
                        selectedChunkId = chunks.groups.first?.id ?? 1
                    }
                    if let fallbackSeason {
                        selectedSeason = fallbackSeason
                    }
                }
            }
        } else {
            derived = .empty
            if !resolvedIsSeries && playTarget == nil {
                playTarget = await Self.loadMoviePlayTarget(client: client, metaId: cardId)
            }
        }

        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        if !preserveLoadedTitle {
            if resolvedIsSeries {
                selectedTab = .episodes
            } else if selectedTab == .episodes {
                selectedTab = .moreLikeThis
            }
        }

        animeIdentity = identity
        title = loadedMeta
        episodesRevision &+= 1
        applyDerivedEpisodeCaches(derived, forRevision: episodesRevision, identity: identity)
        loadingMeta = false

        if resolvedIsSeries {
            let initialEpisodes: [Episode] = derived.isContinuousAnime
                ? (derived.continuousChunks.groups.first(where: { $0.id == selectedChunkId })?.episodes ?? [])
                : (derived.episodesBySeason[selectedSeason] ?? [])
            if !initialEpisodes.isEmpty {
                let startIdx: Int
                if let upNextId = playTarget?.videoId, let idx = initialEpisodes.firstIndex(where: { $0.id == upNextId }) {
                    startIdx = max(0, idx - 2)
                } else {
                    startIdx = 0
                }
                let endIdx = min(initialEpisodes.count, startIdx + 10)
                let fallbackArt = loadedMeta?.card.background ?? card.background
                let stillURLs = initialEpisodes[startIdx..<endIdx].compactMap { $0.thumbnail ?? fallbackArt }
                if !stillURLs.isEmpty {
                    let pixelSize = model.settings.episodeLayout == EpisodeLayoutChoice.list.rawValue
                        ? (isRegular ? 480 : 320)
                        : 640
                    await ImagePipeline.shared.prefetch(urls: stillURLs, maxPixelSize: pixelSize)
                }
            }
        }

        let imdbId = immediateImdbId ?? (loadedMeta?.card.id.hasPrefix("tt") == true ? loadedMeta?.card.id : identity.imdbId)
        let wantsDetails = anime != nil || identity.isAnime
        let anilistId = anime?.anilistId ?? identity.anilistId
        let malId = anime?.malId ?? identity.malId
        let needsDeferredImdbFetch = immediateImdbId == nil && imdbId != nil
        let needsSeriesKindUpgrade = resolvedIsSeries && card.kind != "series"

        async let deferredRatingsTask = (needsDeferredImdbFetch || needsSeriesKindUpgrade)
            ? Self.fetchRatings(client, imdbId: imdbId, kind: resolvedKind) : nil
        async let deferredEpisodeRatingsTask = (resolvedIsSeries && (needsDeferredImdbFetch || needsSeriesKindUpgrade))
            ? Self.fetchEpisodeRatings(client, imdbId: imdbId) : []
        async let deferredTrailerTask = needsDeferredImdbFetch
            ? Self.fetchTrailer(client, imdbId: imdbId) : nil
        async let deferredOrdersTask = (resolvedIsSeries && (needsDeferredImdbFetch || needsSeriesKindUpgrade))
            ? Self.fetchEpisodeOrders(client, imdbId: imdbId) : []
        async let detailsTask = wantsDetails ? Self.fetchAnimeDetails(client, anilistId: anilistId, malId: malId) : nil
        async let collectionTask = Self.fetchCollection(client, collectionId: loadedRich?.collection?.id)

        let earlyRatings = await earlyRatingsTask
        let deferredRatings = await deferredRatingsTask
        let loadedRatings = deferredRatings ?? earlyRatings
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        ratings = loadedRatings
        if let rated = loadedRatings?.rated {
            ViewingLimitCertificationResolver.shared.seed(id: activeCard.id, rated: rated)
        }

        let viewing = activeViewingLimit
        let rawRelated = await relatedTask ?? []
        let filteredRelated = await ViewingLimitCertificationResolver.shared.filterCards(rawRelated, limit: viewing, client: client)
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        related = filteredRelated

        let earlyPerEp = await earlyEpisodeRatingsTask
        let deferredPerEp = await deferredEpisodeRatingsTask
        let perEpisode = deferredPerEp.isEmpty ? earlyPerEp : deferredPerEp
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        var ratingsByKey: [String: EpisodeRatingInfo] = [:]
        ratingsByKey.reserveCapacity(perEpisode.count)
        var scoresByKey: [String: Double] = [:]
        scoresByKey.reserveCapacity(perEpisode.count)
        for item in perEpisode {
            let key = "\(item.season):\(item.episode)"
            if ratingsByKey[key] == nil {
                ratingsByKey[key] = item
                scoresByKey[key] = item.rating
            }
        }
        if !ratingsByKey.isEmpty || !episodeRatings.isEmpty {
            episodeRatings = ratingsByKey
            cachedRatingsByKey = scoresByKey
            episodeRatingsRevision &+= 1
        }

        let loadedDetails = await detailsTask
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        animeDetails = loadedDetails

        let earlyTrailer = await earlyTrailerTask
        let deferredTrailer = await deferredTrailerTask
        let loadedTrailer = deferredTrailer ?? earlyTrailer
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        trailer = loadedTrailer

        let rawCollection = await collectionTask
        let filteredCollection = await ViewingLimitCertificationResolver.shared.filterCards(rawCollection, limit: viewing, client: client)
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        collectionCards = filteredCollection

        let earlyOrders = await earlyOrdersTask
        let deferredOrders = await deferredOrdersTask
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        episodeOrderOptions = deferredOrders.isEmpty ? earlyOrders : deferredOrders

        await evaluateViewingLimit()
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        didFinishFullDetailLoad = true
        detailLoadTask = nil

        if let loadedTrailer,
           !backdropTrailerFailed,
           scenePhase == .active,
           isTop,
           isViewingAllowed,
           model.settings.trailerAutoplay,
           !motionReduced,
           !anyModalPresented {
            startBackdropTrailer(loadedTrailer)
        }
    }

    private var restrictedTopBar: some View {
        HStack {
            if let onBack {
                mediaButton("chevron.backward", label: L10n.Common.back, id: "detail.back", action: onBack)
            }
            Spacer()
            if onClose != nil {
                mediaButton("xmark", label: L10n.Common.close, id: "detail.close", action: triggerClose)
            }
        }
        .padding(.horizontal, 10)
        .padding(.top, 10)
    }

    private var restrictedTitleView: some View {
        let closeAction: (() -> Void)? = onBack ?? (onClose != nil ? { triggerClose() } : nil)
        return VStack(spacing: 0) {
            if inDrawer {
                restrictedTopBar
            }
            Spacer()
            PolarEmptyState(
                icon: "hand.raised.fill",
                title: ViewingLimit.notice,
                message: PolarL10n.string(
                    "apple_detail.viewingLimitRestrictedMessage",
                    defaultValue: "This title exceeds the active profile's viewing restrictions."
                ),
                actionTitle: onBack != nil ? L10n.Common.back : (onClose != nil ? L10n.Common.close : nil),
                actionIcon: onBack != nil ? "chevron.backward" : "xmark",
                action: closeAction
            )
            .padding(.horizontal, 24)
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PolarColors.titlePage.ignoresSafeArea())
    }

    private func evaluateViewingLimit() async {
        let viewing = activeViewingLimit
        guard viewing.isRestricted else {
            viewingLimitVerdict = .show
            return
        }
        if viewingLimitVerdict != .hide {
            viewingLimitVerdict = .wait
        }
        let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
            activeCard,
            anime: anime,
            ratedHint: ratings?.rated,
            limit: viewing,
            client: model.client,
            allowNetworkRatings: true
        )
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        viewingLimitVerdict = allowed ? .show : .hide
        if !allowed {
            teardownBackdropTrailer()
            sourceSheet = nil
            offlinePlayback = nil
        }
    }

    private func startSelectEpisodeOrder(_ groupId: String?) {
        episodeOrderTask?.cancel()
        episodeOrderTask = nil
        guard let groupId else {
            activeOrderResult = nil
            return
        }
        episodeOrderTask = Task {
            await selectEpisodeOrder(groupId)
        }
    }

    private func selectEpisodeOrder(_ groupId: String) async {
        guard let client = model.client, let imdbId = resolvedImdbId else {
            episodeOrderTask = nil
            return
        }
        do {
            let order = try await client.episodeOrder(imdbId: imdbId, groupId: groupId)
            guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
            activeOrderResult = order
            episodeOrderTask = nil
        } catch {
            guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
            episodeOrderTask = nil
            let message = PolarL10n.string(
                "apple_detail.couldntLoadEpisodeOrder",
                defaultValue: "Couldn't load episode order."
            )
            if let polarToast {
                polarToast.show(message, tone: .warning)
            } else {
                inlineNotice = message
            }
        }
    }

    private nonisolated static let backdropAudioSessionQueue = DispatchQueue(
        label: "app.getpolar.backdropAudioSession",
        qos: .utility
    )

    private func configureBackdropAudioSession(muted: Bool) {
        let wasExclusive = backdropAudioSessionExclusive
        backdropAudioSessionExclusive = !muted
        #if os(iOS)
        Self.backdropAudioSessionQueue.async {
            let session = AVAudioSession.sharedInstance()
            if muted {
                try? session.setCategory(.ambient, mode: .default, options: [.mixWithOthers])
                if wasExclusive {
                    try? session.setActive(false, options: [.notifyOthersOnDeactivation])
                }
            } else {
                try? session.setCategory(.playback, mode: .moviePlayback, options: [])
                try? session.setActive(true)
            }
        }
        #endif
    }

    private func restoreBackdropAudioSessionIfNeeded() {
        let hasActiveVideoModal = sourceSheet != nil || offlinePlayback != nil || fullTrailerSheet != nil
        guard backdropAudioSessionExclusive || !backdropTrailerMuted else { return }
        backdropAudioSessionExclusive = false
        guard !hasActiveVideoModal else { return }
        #if os(iOS)
        Self.backdropAudioSessionQueue.async {
            let session = AVAudioSession.sharedInstance()
            try? session.setCategory(.ambient, mode: .default, options: [.mixWithOthers])
            try? session.setActive(false, options: [.notifyOthersOnDeactivation])
        }
        #endif
    }

    private func attachTrailerTimeObserver(player: AVPlayer, sessionId: UUID) {
        guard trailerTimeObserver == nil else { return }
        let interval = CMTime(seconds: 0.1, preferredTimescale: 600)
        trailerTimeObserver = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { time in
            Task { @MainActor in
                guard trailerSessionId == sessionId,
                      !isClosing,
                      !isDisappeared,
                      let currentItem = backdropPlayer?.currentItem else { return }
                handleBackdropTimeTick(time: time, item: currentItem)
            }
        }
    }

    private func detachTrailerTimeObserver(from player: AVPlayer?) {
        if let timeObserver = trailerTimeObserver, let player {
            player.removeTimeObserver(timeObserver)
        }
        trailerTimeObserver = nil
    }

    private func handleHeroVisibilityChanged(isOffScreen: Bool) {
        guard dragCoordinator.isHeroOffScreen != isOffScreen else { return }
        dragCoordinator.isHeroOffScreen = isOffScreen
        trailerClock.isHeroVisible = !isOffScreen
        guard let player = backdropPlayer, !backdropTrailerEnded else { return }
        if isOffScreen {
            detachTrailerTimeObserver(from: player)
            if backdropTrailerMuted && !trailerClock.isScrubbing {
                trailerClock.pausedForOffScreen = true
                player.pause()
            }
        } else {
            if let item = player.currentItem {
                handleBackdropTimeTick(time: player.currentTime(), item: item)
            }
            if !isClosing, !isDisappeared, scenePhase == .active, !anyModalPresented {
                attachTrailerTimeObserver(player: player, sessionId: trailerSessionId)
            }
            if trailerClock.pausedForOffScreen {
                trailerClock.pausedForOffScreen = false
                resumeBackdropTrailerIfEligible()
            }
        }
    }

    private func startBackdropTrailer(_ video: TrailerVideo) {
        guard !isClosing, !isDisappeared, isTop, scenePhase == .active else { return }
        guard let url = URL(string: video.url), url.scheme == "https" || url.scheme == "http" else { return }
        teardownBackdropTrailer(restoreAudioSession: false)
        let sessionId = UUID()
        trailerSessionId = sessionId
        backdropTrailerMuted = !model.settings.trailerSound
        backdropTrailerFailed = false
        let muted = backdropTrailerMuted
        configureBackdropAudioSession(muted: muted)
        backdropTrailerEnded = false
        trailerClock.reset()
        trailerClock.isHeroVisible = !dragCoordinator.isHeroOffScreen

        trailerLoadTask = Task { @MainActor in
            let work = Task.detached(priority: .userInitiated) { () -> UncheckedTrailerPlayerBox? in
                guard !Task.isCancelled else { return nil }
                let item = AVPlayerItem(url: url)
                guard !Task.isCancelled else { return nil }
                let player = AVPlayer(playerItem: item)
                player.isMuted = muted
                player.actionAtItemEnd = .pause
                player.preventsDisplaySleepDuringVideoPlayback = false
                player.audiovisualBackgroundPlaybackPolicy = .pauses
                return UncheckedTrailerPlayerBox(player: player, item: item)
            }
            let built = await withTaskCancellationHandler {
                await work.value
            } onCancel: {
                work.cancel()
            }
            guard let built,
                  !Task.isCancelled,
                  !isClosing,
                  !isDisappeared,
                  isTop,
                  scenePhase == .active,
                  !anyModalPresented,
                  trailerSessionId == sessionId else {
                if let built {
                    DispatchQueue.global(qos: .utility).async {
                        _ = built.player
                    }
                }
                if trailerSessionId == sessionId {
                    trailerLoadTask = nil
                    restoreBackdropAudioSessionIfNeeded()
                }
                return
            }

            let player = built.player
            let item = built.item
            player.isMuted = backdropTrailerMuted
            backdropPlayer = player
            trailerClock.isVisible = true
            trailerLoadTask = nil

            trailerStatusObservation = item.observe(\.status, options: [.initial, .new]) { observed, _ in
                if observed.status == .failed {
                    Task { @MainActor in
                        guard trailerSessionId == sessionId, !isClosing, !isDisappeared else { return }
                        backdropTrailerFailed = true
                        teardownBackdropTrailer()
                    }
                }
            }

            trailerFailedToEndObserver = NotificationCenter.default.addObserver(
                forName: .AVPlayerItemFailedToPlayToEndTime,
                object: item,
                queue: .main
            ) { _ in
                Task { @MainActor in
                    guard trailerSessionId == sessionId, !isClosing, !isDisappeared else { return }
                    backdropTrailerFailed = true
                    teardownBackdropTrailer()
                }
            }

            trailerEndObserver = NotificationCenter.default.addObserver(
                forName: .AVPlayerItemDidPlayToEndTime,
                object: item,
                queue: .main
            ) { _ in
                Task { @MainActor in
                    guard trailerSessionId == sessionId,
                          !isClosing,
                          !isDisappeared,
                          !trailerClock.isScrubbing else { return }
                    backdropTrailerEnded = true
                    trailerClock.isVisible = false
                    trailerClock.pausedForOffScreen = false
                    detachTrailerTimeObserver(from: backdropPlayer)
                    if trailerClock.duration > 0 {
                        trailerClock.currentTime = trailerClock.duration
                    }
                    restoreBackdropAudioSessionIfNeeded()
                }
            }

            if dragCoordinator.isHeroOffScreen {
                if backdropTrailerMuted {
                    trailerClock.pausedForOffScreen = true
                } else {
                    player.play()
                }
            } else {
                trailerClock.pausedForOffScreen = false
                attachTrailerTimeObserver(player: player, sessionId: sessionId)
                player.play()
            }
        }
    }

    private func teardownBackdropTrailer(restoreAudioSession: Bool = true) {
        trailerLoadTask?.cancel()
        trailerLoadTask = nil
        trailerSessionId = UUID()
        trailerStatusObservation?.invalidate()
        trailerStatusObservation = nil
        let oldPlayer = backdropPlayer
        detachTrailerTimeObserver(from: oldPlayer)
        if let observer = trailerEndObserver {
            NotificationCenter.default.removeObserver(observer)
            trailerEndObserver = nil
        }
        if let observer = trailerFailedToEndObserver {
            NotificationCenter.default.removeObserver(observer)
            trailerFailedToEndObserver = nil
        }
        oldPlayer?.pause()
        backdropPlayer = nil
        if let oldPlayer {
            let box = UncheckedPlayerReleaseBox(player: oldPlayer)
            DispatchQueue.global(qos: .utility).async {
                _ = box.player
            }
        }
        trailerClock.reset()
        trailerClock.pausedForOffScreen = false
        if restoreAudioSession {
            restoreBackdropAudioSessionIfNeeded()
        }
    }

    private func handleBackdropTimeTick(time: CMTime, item: AVPlayerItem) {
        let rawDuration = item.duration
        if rawDuration.isNumeric {
            let durationSeconds = rawDuration.seconds
            if durationSeconds.isFinite && durationSeconds > 0 {
                if abs(trailerClock.duration - durationSeconds) >= 0.05 {
                    trailerClock.duration = durationSeconds
                }
            }
        }
        guard !trailerClock.isScrubbing, !trailerClock.seekInFlight, time.isNumeric else { return }
        let seconds = time.seconds
        guard seconds.isFinite else { return }
        let clamped = trailerClock.duration > 0 ? min(max(seconds, 0), trailerClock.duration) : max(seconds, 0)
        if abs(trailerClock.currentTime - clamped) >= 0.02 {
            trailerClock.currentTime = clamped
        }
    }

    private func replayBackdropTrailer() {
        guard let player = backdropPlayer else { return }
        trailerClock.isScrubbing = false
        trailerClock.scrubProgress = 0
        trailerClock.currentTime = 0
        trailerClock.isVisible = true
        trailerClock.pausedForOffScreen = false
        backdropTrailerEnded = false
        let sessionId = trailerSessionId
        let seekGeneration = trailerClock.seekGeneration &+ 1
        trailerClock.seekGeneration = seekGeneration
        trailerClock.seekInFlight = true
        if !dragCoordinator.isHeroOffScreen {
            attachTrailerTimeObserver(player: player, sessionId: sessionId)
        }
        configureBackdropAudioSession(muted: backdropTrailerMuted)
        player.seek(to: .zero, toleranceBefore: .zero, toleranceAfter: .zero) { finished in
            Task { @MainActor in
                guard trailerSessionId == sessionId else { return }
                if trailerClock.seekGeneration == seekGeneration {
                    trailerClock.seekInFlight = false
                }
                if finished,
                   !trailerClock.isScrubbing,
                   !backdropTrailerEnded,
                   isTop,
                   !isClosing,
                   !isDisappeared,
                   scenePhase == .active,
                   !anyModalPresented {
                    backdropPlayer?.play()
                }
            }
        }
    }

    private func beginTrailerScrub(atFraction fraction: Double) {
        guard let player = backdropPlayer, trailerClock.duration > 0, !backdropTrailerEnded else { return }
        if !trailerClock.isScrubbing {
            trailerClock.wasPlayingBeforeScrub = trailerClock.seekInFlight || player.timeControlStatus != .paused || player.rate > 0
            player.pause()
            trailerClock.isScrubbing = true
            trailerClock.seekInFlight = false
            trailerClock.lastScrubSeekAt = .now
            PolarHaptics.impact(.light, intensity: 0.45)
            trailerClock.scrubProgress = min(max(fraction, 0), 1)
        } else {
            updateTrailerScrub(toFraction: fraction)
        }
    }

    private func updateTrailerScrub(toFraction fraction: Double) {
        guard let player = backdropPlayer, trailerClock.duration > 0 else { return }
        let clamped = min(max(fraction, 0), 1)
        trailerClock.scrubProgress = clamped
        let now = ContinuousClock.now
        if now - trailerClock.lastScrubSeekAt >= .milliseconds(140) {
            trailerClock.lastScrubSeekAt = now
            let dur = trailerClock.duration
            let maxSeekTime = dur > 0.5 ? max(0, dur - 0.15) : dur
            let targetSeconds = min(clamped * dur, maxSeekTime)
            let targetTime = CMTime(seconds: targetSeconds, preferredTimescale: 600)
            let tolerance = CMTime(seconds: 0.2, preferredTimescale: 600)
            player.seek(to: targetTime, toleranceBefore: tolerance, toleranceAfter: tolerance)
        }
    }

    private func commitTrailerScrub(toFraction fraction: Double) {
        guard let player = backdropPlayer, trailerClock.duration > 0 else {
            trailerClock.isScrubbing = false
            trailerClock.wasPlayingBeforeScrub = false
            return
        }
        let clamped = min(max(fraction, 0), 1)
        let dur = trailerClock.duration
        let maxSeekTime = dur > 0.5 ? max(0, dur - 0.15) : dur
        let targetSeconds = min(clamped * dur, maxSeekTime)
        trailerClock.currentTime = targetSeconds
        trailerClock.scrubProgress = dur > 0 ? targetSeconds / dur : 0
        trailerClock.isScrubbing = false

        let shouldResume = trailerClock.wasPlayingBeforeScrub
        trailerClock.wasPlayingBeforeScrub = false
        let sessionId = trailerSessionId
        let seekGeneration = trailerClock.seekGeneration &+ 1
        trailerClock.seekGeneration = seekGeneration
        trailerClock.seekInFlight = true

        let targetTime = CMTime(seconds: targetSeconds, preferredTimescale: 600)
        player.seek(to: targetTime, toleranceBefore: .zero, toleranceAfter: .zero) { finished in
            Task { @MainActor in
                guard trailerSessionId == sessionId else { return }
                if trailerClock.seekGeneration == seekGeneration {
                    trailerClock.seekInFlight = false
                }
                if finished,
                   shouldResume,
                   !trailerClock.isScrubbing,
                   !backdropTrailerEnded,
                   isTop,
                   !isClosing,
                   !isDisappeared,
                   scenePhase == .active,
                   !anyModalPresented {
                    backdropPlayer?.play()
                }
            }
        }
    }

    private func cancelTrailerScrub() {
        guard trailerClock.isScrubbing else { return }
        commitTrailerScrub(toFraction: trailerClock.scrubProgress)
    }

    private static func fetchRatings(_ client: PolarClient, imdbId: String?, kind: String) async -> TitleRatings? {
        guard let imdbId else { return nil }
        return await client.ratings(imdbId: imdbId, kind: kind)
    }

    private static func fetchEpisodeRatings(_ client: PolarClient, imdbId: String?) async -> [EpisodeRatingInfo] {
        guard let imdbId else { return [] }
        return await client.episodeRatings(imdbId: imdbId)
    }

    private static func fetchAnimeDetails(_ client: PolarClient, anilistId: UInt32?, malId: UInt32?) async -> AnimeDetailsInfo? {
        guard anilistId != nil || malId != nil else { return nil }
        return try? await client.animeDetails(anilistId: anilistId, malId: malId)
    }

    private static func fetchTrailer(_ client: PolarClient, imdbId: String?) async -> TrailerVideo? {
        guard let imdbId else { return nil }
        return await client.trailer(imdbId: imdbId)
    }

    private static func fetchCollection(_ client: PolarClient, collectionId: UInt64?) async -> [Card] {
        guard let collectionId else { return [] }
        return (try? await client.collection(collectionId: collectionId)) ?? []
    }

    private static func fetchEpisodeOrders(_ client: PolarClient, imdbId: String?) async -> [EpisodeOrderOption] {
        guard let imdbId else { return [] }
        return (try? await client.episodeOrders(imdbId: imdbId)) ?? []
    }

    /// Maps series-wide absolute episode numbers (e.g. `animefillerlist`) to per-season
    /// episode numbers for `season`, discarding episodes belonging to other seasons.
    private func seasonRelativeNumbers(fromSeriesWide numbers: [UInt32], season: UInt32) -> [UInt32] {
        guard !numbers.isEmpty, season > 0 else { return [] }
        let regularSorted = (title?.episodes ?? [])
            .filter { $0.season > 0 }
            .sorted { ($0.season, $0.episode) < ($1.season, $1.episode) }
        if !regularSorted.isEmpty {
            var episodeForAbs: [UInt32: UInt32] = [:]
            for (idx, ep) in regularSorted.enumerated() where ep.season == season {
                episodeForAbs[UInt32(idx + 1)] = ep.episode
            }
            return numbers.compactMap { episodeForAbs[$0] }
        }
        let priorRegularCount = UInt32(
            cachedEpisodesBySeason
                .filter { $0.key > 0 && $0.key < season }
                .values
                .reduce(0) { $0 + $1.count }
        )
        return numbers.compactMap { $0 > priorRegularCount ? ($0 - priorRegularCount) : nil }
    }

    /// Filler and recap marks for `season`, supporting multi-cour mappings and `animefillerlist` absolute numbers (`#19` P1.8).
    private func loadFlags(for season: UInt32) async {
        guard !isClosing, !isDisappeared, let client = model.client else { return }
        guard let identity = animeIdentity, identity.isAnime || anime != nil else { return }
        let titles = [anime?.titleEnglish, anime?.titleRomaji, activeCard.name].compactMap { $0 }

        if cachedIsContinuousAnime {
            guard continuousFlags == nil else { return }
            guard let malId = AnimeContinuousOrder.primaryTvMalId(
                animeSeasons: identity.seasons,
                fallback: anime?.malId ?? identity.malId
            ) else { return }
            let flags = await client.animeEpisodeFlags(malId: malId, titles: titles)
            guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
            continuousFlags = EpisodeFlagSet(filler: Set(flags.filler), recap: Set(flags.recap))
            return
        }

        guard flagsBySeason[season] == nil, !loadingFlagSeasons.contains(season) else { return }
        loadingFlagSeasons.insert(season)
        defer { loadingFlagSeasons.remove(season) }

        let matchedMappings = identity.seasons.filter { ($0.tmdbSeason ?? $0.season) == season }
        let mappings = matchedMappings.isEmpty
            ? identity.seasons.filter { $0.season == season }
            : matchedMappings

        if !mappings.isEmpty {
            var mergedFiller = Set<UInt32>()
            var mergedRecap = Set<UInt32>()
            var seenMalIds = Set<UInt32>()
            for mapping in mappings {
                guard let malId = mapping.malId, seenMalIds.insert(malId).inserted else { continue }
                let flags = await client.animeEpisodeFlags(malId: malId, titles: titles)
                guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
                let isSeriesWide = flags.source?.lowercased() == "animefillerlist"
                if isSeriesWide {
                    mergedFiller.formUnion(seasonRelativeNumbers(fromSeriesWide: flags.filler, season: season))
                    mergedRecap.formUnion(seasonRelativeNumbers(fromSeriesWide: flags.recap, season: season))
                } else {
                    let offset = mapping.episodeOffset ?? 0
                    for n in flags.filler { mergedFiller.insert(n + offset) }
                    for n in flags.recap { mergedRecap.insert(n + offset) }
                }
            }
            flagsBySeason[season] = EpisodeFlagSet(filler: mergedFiller, recap: mergedRecap)
            return
        }

        let fallback = (identity.seasons.count <= 1 || season <= 1) ? (anime?.malId ?? identity.malId) : nil
        guard let malId = fallback else { return }
        let flags = await client.animeEpisodeFlags(malId: malId, titles: titles)
        guard !Task.isCancelled, !isClosing, !isDisappeared else { return }
        if flags.source?.lowercased() == "animefillerlist" {
            flagsBySeason[season] = EpisodeFlagSet(
                filler: Set(seasonRelativeNumbers(fromSeriesWide: flags.filler, season: season)),
                recap: Set(seasonRelativeNumbers(fromSeriesWide: flags.recap, season: season))
            )
        } else {
            flagsBySeason[season] = EpisodeFlagSet(filler: Set(flags.filler), recap: Set(flags.recap))
        }
    }

    private func startSeasonDownload() {
        seasonDownloadTask?.cancel()
        seasonDownloadTask = Task {
            await downloadSeason()
        }
    }

    private func downloadSeason() async {
        guard isViewingAllowed, !isPrimaryActionBlocked else { return }
        guard let client = model.client else { return }
        let batch = activeDownloadBatch
        batchDownloading = true
        defer {
            batchDownloading = false
            seasonDownloadTask = nil
        }

        let hideAnime4k = isAnime && model.settings.animeNo4k
        var queued = 0
        for ep in batch.episodes {
            if Task.isCancelled { break }
            if model.downloadForVideo(ep.id) != nil { continue }
            if EpisodeState(ep, progress: nil).unreleased { continue }
            // Pass `animeNo4k: false` to Rust FFI so 4K streams aren't unconditionally stripped (#18 P0.1).
            let response = await client.sourcesForOptions(
                kind: "series",
                videoId: ep.id,
                device: model.currentDeviceCapabilities(),
                runtimeSec: estimatedRuntimeSeconds,
                connectionMbps: nil,
                isAnime: isAnime,
                animeNo4k: false
            )
            if Task.isCancelled { break }
            let eligible = response.sources.filter { item in
                guard !item.source.otherEpisode,
                      let url = URL(string: item.source.url),
                      let scheme = url.scheme?.lowercased(),
                      scheme == "http" || scheme == "https" else {
                    return false
                }
                return true
            }
            let orderedCandidates: [ScoredSourceItem]
            if hideAnime4k {
                let non4k = eligible.filter { SourceFilterState.resolutionOf($0.quality) != .uhd }
                let uhd = eligible.filter { SourceFilterState.resolutionOf($0.quality) == .uhd }
                orderedCandidates = non4k + uhd
            } else {
                orderedCandidates = eligible
            }
            guard !orderedCandidates.isEmpty else { continue }
            let code = episodeDisplayCode(season: ep.season, episode: ep.episode, videoId: ep.id)
            let req = SourceSheetRequest(
                card: activeCard,
                videoId: ep.id,
                subtitle: ep.title.isEmpty ? code : "\(code) · \(ep.title)",
                season: ep.season,
                episode: ep.episode,
                episodeTitle: ep.title,
                runtimeSec: estimatedRuntimeSeconds,
                episodes: title?.episodes ?? [],
                isAnime: isAnime,
                fillerEpisodeIDs: resolvedFillerEpisodeIDs
            )
            for candidate in orderedCandidates {
                if (try? model.startDownload(source: candidate.source, request: req)) != nil {
                    queued += 1
                    break
                }
            }
        }
        guard !Task.isCancelled else { return }
        let message = queued > 0
            ? PolarL10n.format(
                "apple_detail.queuedEpisodesForDownload",
                defaultValue: "Queued %1$lld episodes for offline download.",
                Int64(queued)
            )
            : PolarL10n.string(
                "apple_detail.noDownloadableRemainingSources",
                defaultValue: "No downloadable sources found for the remaining episodes."
            )
        if let polarToast {
            polarToast.show(message, tone: queued > 0 ? .success : .info)
        } else {
            inlineNotice = message
        }
    }
}

// MARK: - Detail Supporting Views & Styles

private struct DetailScrollChromeState: Equatable, Sendable {
    let showPinnedBar: Bool
    let isHeroOffScreen: Bool
    let isAtTop: Bool
    let overscrollY: CGFloat
    let headerOffsetBucket: Int
}

/// Isolated 10Hz trailer clock & scrub state read ONLY by `BackdropTrailerSeekBarHost` / `BackdropTrailerSeekBar`
/// so trailer time ticks never invalidate `TitleDetailView.body`.
@MainActor
@Observable
private final class TrailerClockState {
    var currentTime: Double = 0
    var duration: Double = 0
    var isScrubbing: Bool = false
    var scrubProgress: Double = 0
    var isVisible: Bool = false

    @ObservationIgnored var isHeroVisible: Bool = true
    @ObservationIgnored var pausedForOffScreen: Bool = false
    @ObservationIgnored var wasPlayingBeforeScrub: Bool = false
    @ObservationIgnored var lastScrubSeekAt: ContinuousClock.Instant = .now
    @ObservationIgnored var seekInFlight: Bool = false
    @ObservationIgnored var seekGeneration: UInt64 = 0

    func reset() {
        currentTime = 0
        duration = 0
        isScrubbing = false
        scrubProgress = 0
        isVisible = false
        wasPlayingBeforeScrub = false
        seekInFlight = false
    }
}

/// Isolated pull-down overscroll offset read ONLY by `StretchyMediaBackdrop`.
@MainActor
@Observable
private final class DetailOverscrollState {
    var overscrollY: CGFloat = 0
}

/// Non-observable scroll/drag tracker so crossing scroll boundaries or dragging never invalidates `TitleDetailView.body`.
@MainActor
private final class DrawerScrollDragCoordinator {
    var isScrollAtTop: Bool = true
    var isDraggingSheet: Bool = false
    var isHeroOffScreen: Bool = false
    var scrollOffsetY: CGFloat = 0
    var stageTopGlobalY: CGFloat = 0

    // Per-gesture initial state preventing mid-scroll hijacks and teleport jumps.
    var gestureActive: Bool = false
    var gestureStartedAtTop: Bool = false
    var gestureLockedOut: Bool = false
    var latchStartDy: CGFloat = 0

    func resetGesture() {
        isDraggingSheet = false
        gestureActive = false
        gestureStartedAtTop = false
        gestureLockedOut = false
        latchStartDy = 0
    }
}

/// Single unified pull-to-dismiss gesture for the drawer detail scroll view (isolates `@GestureState`
/// from `TitleDetailView.body` and eliminates duplicate concurrent drag gestures on the media header).
private struct DrawerPullToDismissModifier: ViewModifier {
    let enabled: Bool
    let coordinator: DrawerScrollDragCoordinator
    let trailerClock: TrailerClockState
    let headerHeight: CGFloat
    let onDragChanged: ((CGFloat) -> Void)?
    let onDragEnded: ((CGFloat, CGFloat) -> Void)?

    @GestureState private var dragLive = false

    func body(content: Content) -> some View {
        if enabled {
            content
                .simultaneousGesture(
                    DragGesture(minimumDistance: 8, coordinateSpace: .global)
                        .updating($dragLive) { _, state, _ in
                            state = true
                        }
                        .onChanged { value in
                            let dx = value.translation.width
                            let dy = value.translation.height
                            if !coordinator.isDraggingSheet {
                                if !coordinator.gestureActive {
                                    coordinator.gestureActive = true
                                    coordinator.gestureStartedAtTop = coordinator.isScrollAtTop
                                    if !coordinator.gestureStartedAtTop || trailerClock.isScrubbing {
                                        coordinator.gestureLockedOut = true
                                    }
                                }
                                if coordinator.gestureLockedOut { return }
                                if trailerClock.isScrubbing || !coordinator.isScrollAtTop || dy < -4 || abs(dx) > abs(dy) {
                                    coordinator.gestureLockedOut = true
                                    return
                                }
                                let visibleHeaderHeight = max(0, headerHeight - coordinator.scrollOffsetY)
                                let localStartY = value.startLocation.y - coordinator.stageTopGlobalY
                                let startedInHeader = !coordinator.isHeroOffScreen
                                    && localStartY >= 0
                                    && localStartY <= visibleHeaderHeight
                                if startedInHeader {
                                    guard dy > 6, abs(dy) > abs(dx) * 1.1 else { return }
                                } else {
                                    guard dy > 10, abs(dy) > abs(dx) * 1.35 else { return }
                                }
                                coordinator.latchStartDy = dy
                                coordinator.isDraggingSheet = true
                            }
                            onDragChanged?(max(0, dy - coordinator.latchStartDy))
                        }
                        .onEnded { value in
                            let wasDragging = coordinator.isDraggingSheet
                            let latchDy = coordinator.latchStartDy
                            coordinator.resetGesture()
                            guard wasDragging else { return }
                            let adjustedDy = max(0, value.translation.height - latchDy)
                            let adjustedPredicted = max(0, value.predictedEndTranslation.height - latchDy)
                            onDragEnded?(adjustedDy, adjustedPredicted)
                        }
                )
                .onChange(of: dragLive) { _, active in
                    if !active {
                        let wasDragging = coordinator.isDraggingSheet
                        coordinator.resetGesture()
                        if wasDragging {
                            onDragEnded?(0, 0)
                        }
                    }
                }
        } else {
            content
        }
    }
}

/// Leaf view owning the stretchy 16:9 media artwork & backdrop trailer video so `overscrollY`
/// invalidates ONLY this backdrop instead of the entire `TitleDetailView.body`.
private struct StretchyMediaBackdrop: View {
    let width: CGFloat
    let baseHeight: CGFloat
    let headerArt: String?
    let headerArtFallback: String?
    let backdropPlayer: AVPlayer?
    let backdropTrailerEnded: Bool
    let inDrawer: Bool
    let overscrollState: DetailOverscrollState

    @Environment(\.motionReduced) private var motionReduced

    var body: some View {
        let reduced = motionReduced
        let overscroll = overscrollState.overscrollY
        let pullDown = ((inDrawer || !reduced) && overscroll < 0) ? abs(overscroll) : 0
        let maxParallax = baseHeight * 0.45
        let mediaHeight = baseHeight + pullDown

        ZStack(alignment: .bottomLeading) {
            PolarImage(url: headerArt, fallbackURL: headerArtFallback, maxPixelSize: 1200)
                .frame(width: max(1, width), height: mediaHeight)
                .visualEffect { content, proxy in
                    let minY = proxy.frame(in: .scrollView(axis: .vertical)).minY
                    let parallax: CGFloat = (!reduced && minY < 0)
                        ? min(maxParallax, -minY * 0.32)
                        : 0
                    return content.offset(y: parallax)
                }
                .clipped()

            if let backdropPlayer, !backdropTrailerEnded {
                BackdropVideoLayer(player: backdropPlayer)
                    .frame(width: max(1, width), height: mediaHeight)
                    .visualEffect { content, proxy in
                        let minY = proxy.frame(in: .scrollView(axis: .vertical)).minY
                        let parallax: CGFloat = (!reduced && minY < 0)
                            ? min(maxParallax, -minY * 0.32)
                            : 0
                        return content.offset(y: parallax)
                    }
                    .clipped()
                    .allowsHitTesting(false)
                    .transition(.opacity.animation(PolarMotion.adaptive(.easeInOut(duration: 0.35), reduced: motionReduced)))
            }
        }
    }
}

/// Leaf host that observes `clock.isVisible` and `clock.duration` so `TitleDetailView.body` never observes trailer clock state.
private struct BackdropTrailerSeekBarHost: View {
    let clock: TrailerClockState
    let horizontalInset: CGFloat
    let onScrubBegin: (Double) -> Void
    let onScrubChange: (Double) -> Void
    let onScrubEnd: (Double) -> Void
    let onScrubCancel: () -> Void

    @Environment(\.motionReduced) private var motionReduced

    var body: some View {
        let visible = clock.isVisible && clock.duration > 0
        ZStack {
            if visible {
                BackdropTrailerSeekBar(
                    clock: clock,
                    horizontalInset: horizontalInset,
                    onScrubBegin: onScrubBegin,
                    onScrubChange: onScrubChange,
                    onScrubEnd: onScrubEnd,
                    onScrubCancel: onScrubCancel
                )
                .offset(y: 6)
                .allowsHitTesting(true)
                .transition(.opacity)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: motionReduced), value: visible)
    }
}

private struct DetailScrollOffsetKey: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = nextValue()
    }
}

/// Icon action label content for `TitleDetailView` (`24pt` glyph, `10.5pt` label, equal-width slot `>= 44pt` tall).
private struct DetailActionIconContent: View {
    let icon: String
    let label: String
    let active: Bool

    var body: some View {
        VStack(spacing: 6) {
            Image(systemName: icon)
                .font(.system(size: 24, weight: .regular))
                .frame(height: 28)
                .contentTransition(.symbolEffect(.replace))
                .symbolEffect(.bounce, value: active)
            Text(label)
                .font(.polar(10.5, weight: .medium))
                .foregroundStyle(PolarColors.inkSecondary)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
        }
        .frame(maxWidth: .infinity, minHeight: 54)
        .padding(.vertical, 4)
        .contentShape(Rectangle())
    }
}

/// Applies `PolarIconPressStyle` scale/opacity AND tints glyph with `@Environment(\.polarAccent)` when active or pressed (`#20` Sec 5).
private struct DetailActionIconButtonStyle: ButtonStyle {
    let active: Bool
    @Environment(\.polarAccent) private var accent
    @Environment(\.motionReduced) private var reduced

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle((active || configuration.isPressed) ? accent : PolarColors.ink)
            .opacity(configuration.isPressed ? 0.72 : 1)
            .scaleEffect(configuration.isPressed && !reduced ? 0.92 : 1)
            .animation(reduced ? PolarMotion.reduced : PolarMotion.press, value: configuration.isPressed)
    }
}

/// Top-aligned portrait avatar backed by `ImagePipeline` so cast/crew/VA faces never have foreheads sliced (`#19` P2.12).
private struct PortraitAvatarView: View {
    let url: String?
    let size: CGFloat
    let fallbackInitial: String

    @Environment(\.motionReduced) private var reduceMotion
    @State private var image: UIImage?
    @State private var loadedURL: String?

    init(url: String?, size: CGFloat, fallbackInitial: String) {
        self.url = url
        self.size = size
        self.fallbackInitial = fallbackInitial
        if let url, !url.isEmpty,
           let cached = ImagePipeline.shared.cachedImageNow(for: url, sizes: [280, 200, 160, 120]) {
            _image = State(initialValue: cached)
            _loadedURL = State(initialValue: url)
        }
    }

    var body: some View {
        ZStack {
            Circle().fill(PolarColors.surfaceElevated)
            if let image, loadedURL == url {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFill()
                    .frame(width: size, height: size, alignment: .top)
                    .clipped()
                    .clipShape(Circle())
                    .transition(reduceMotion ? .identity : .opacity)
            } else {
                Text(fallbackInitial)
                    .font(.polar(max(13, size * 0.3), weight: .bold))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
        .frame(width: size, height: size)
        .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
        .task(id: url ?? "") {
            guard let url, !url.isEmpty else {
                image = nil
                loadedURL = nil
                return
            }
            if loadedURL == url, image != nil { return }
            let targetPx = max(120, Int((size * 3).rounded()))
            let loaded = await ImagePipeline.shared.load(urlString: url, maxPixelSize: targetPx)
            guard !Task.isCancelled else { return }
            if reduceMotion {
                image = loaded
                loadedURL = loaded != nil ? url : nil
            } else {
                withAnimation(PolarMotion.imageFade) {
                    image = loaded
                    loadedURL = loaded != nil ? url : nil
                }
            }
        }
    }
}

/// Top-aligned rectangular portrait (e.g., anime characters) backed by `ImagePipeline`.
private struct PortraitCardImageView: View {
    let url: String?
    let width: CGFloat
    let height: CGFloat
    let cornerRadius: CGFloat

    @Environment(\.motionReduced) private var reduceMotion
    @State private var image: UIImage?
    @State private var loadedURL: String?

    init(url: String?, width: CGFloat, height: CGFloat, cornerRadius: CGFloat = PolarRadii.poster) {
        self.url = url
        self.width = width
        self.height = height
        self.cornerRadius = cornerRadius
        if let url, !url.isEmpty,
           let cached = ImagePipeline.shared.cachedImageNow(for: url, sizes: [320, 280, 240]) {
            _image = State(initialValue: cached)
            _loadedURL = State(initialValue: url)
        }
    }

    var body: some View {
        ZStack {
            PolarColors.surfaceElevated
            if let image, loadedURL == url {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFill()
                    .frame(width: width, height: height, alignment: .top)
                    .clipped()
                    .transition(reduceMotion ? .identity : .opacity)
            } else {
                Image(systemName: "person.fill")
                    .font(.polar(20, weight: .medium))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
        }
        .frame(width: width, height: height)
        .clipShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
        .task(id: url ?? "") {
            guard let url, !url.isEmpty else {
                image = nil
                loadedURL = nil
                return
            }
            if loadedURL == url, image != nil { return }
            let loaded = await ImagePipeline.shared.load(urlString: url, maxPixelSize: 280)
            guard !Task.isCancelled else { return }
            if reduceMotion {
                image = loaded
                loadedURL = loaded != nil ? url : nil
            } else {
                withAnimation(PolarMotion.imageFade) {
                    image = loaded
                    loadedURL = loaded != nil ? url : nil
                }
            }
        }
    }
}

private struct UncheckedPlayerReleaseBox: @unchecked Sendable {
    let player: AVPlayer
}

private struct UncheckedTrailerPlayerBox: @unchecked Sendable {
    let player: AVPlayer
    let item: AVPlayerItem
}

/// Aspect-fill video layer for muted backdrop trailer previews (`UIViewRepresentable` wrapping `AVPlayerLayer`).
private struct BackdropVideoLayer: UIViewRepresentable {
    let player: AVPlayer

    final class PlayerHostView: UIView {
        override static var layerClass: AnyClass { AVPlayerLayer.self }
        var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
    }

    func makeUIView(context: Context) -> PlayerHostView {
        let view = PlayerHostView()
        view.backgroundColor = .clear
        view.playerLayer.videoGravity = .resizeAspectFill
        view.playerLayer.player = player
        return view
    }

    func updateUIView(_ uiView: PlayerHostView, context: Context) {
        if uiView.playerLayer.player !== player {
            let oldPlayer = uiView.playerLayer.player
            uiView.playerLayer.player = player
            if let oldPlayer {
                let box = UncheckedPlayerReleaseBox(player: oldPlayer)
                DispatchQueue.global(qos: .utility).async {
                    _ = box.player
                }
            }
        }
    }

    static func dismantleUIView(_ uiView: PlayerHostView, coordinator: ()) {
        if let oldPlayer = uiView.playerLayer.player {
            uiView.playerLayer.player = nil
            let box = UncheckedPlayerReleaseBox(player: oldPlayer)
            DispatchQueue.global(qos: .utility).async {
                _ = box.player
            }
        }
    }
}

/// Low-profile, cinema-grade scrubbable progress bar anchored directly under the backdrop trailer.
private struct BackdropTrailerSeekBar: View {
    let clock: TrailerClockState
    let horizontalInset: CGFloat
    let onScrubBegin: (Double) -> Void
    let onScrubChange: (Double) -> Void
    let onScrubEnd: (Double) -> Void
    let onScrubCancel: () -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.layoutDirection) private var appLayoutDirection
    @Environment(\.motionReduced) private var motionReduced
    @GestureState private var dragGestureLive = false
    @State private var measuredPillWidth: CGFloat = 86

    private var currentTime: Double { clock.currentTime }
    private var duration: Double { clock.duration }
    private var isScrubbing: Bool { clock.isScrubbing }
    private var scrubProgress: Double { clock.scrubProgress }

    private var displayedProgress: Double {
        if isScrubbing {
            return min(max(scrubProgress, 0), 1)
        }
        guard duration > 0 else { return 0 }
        return min(max(currentTime / duration, 0), 1)
    }

    private var displayedSeconds: Double {
        displayedProgress * max(0, duration)
    }

    private var remainingSeconds: Double {
        let total = max(0, Int(duration.rounded(.down)))
        let elapsed = min(total, max(0, Int(displayedSeconds.rounded(.down))))
        return Double(max(0, total - elapsed))
    }

    private var trackFillColor: Color {
        if colorScheme == .dark {
            return Color.white.opacity(isScrubbing ? 0.28 : 0.22)
        }
        return Color.black.opacity(isScrubbing ? 0.18 : 0.13)
    }

    private var progressFillColor: Color {
        if colorScheme == .dark {
            return isScrubbing ? PolarColors.progress : Color.white.opacity(0.92)
        }
        return isScrubbing ? PolarColors.ink : PolarColors.ink.opacity(0.84)
    }

    private var thumbColor: Color {
        colorScheme == .dark ? PolarColors.progress : PolarColors.ink
    }

    var body: some View {
        GeometryReader { geo in
            let width = max(1, geo.size.width)
            let trackHeight: CGFloat = isScrubbing ? 5.5 : 2.5
            let thumbSize: CGFloat = 11
            let trackCenterY: CGFloat = 20
            let fillWidth = width * CGFloat(displayedProgress)
            let thumbHalf = thumbSize / 2
            let thumbX = min(max(thumbHalf, fillWidth), max(thumbHalf, width - thumbHalf))

            let countdownOnPhysicalLeft = appLayoutDirection == .rightToLeft

            ZStack(alignment: .topLeading) {
                ZStack(alignment: .leading) {
                    Rectangle()
                        .fill(trackFillColor)
                    Rectangle()
                        .fill(progressFillColor)
                        .frame(width: max(0, fillWidth))
                }
                .frame(width: width, height: trackHeight)
                .position(x: width / 2, y: trackCenterY)

                if isScrubbing {
                    Circle()
                        .fill(thumbColor)
                        .frame(width: thumbSize, height: thumbSize)
                        .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.55 : 0.22), radius: 4, y: 1)
                        .position(x: thumbX, y: trackCenterY)
                        .transition(motionReduced ? .opacity : .scale(scale: 0.4).combined(with: .opacity))
                }
            }
            .frame(width: width, height: 28)
            .overlay(alignment: countdownOnPhysicalLeft ? .topLeading : .topTrailing) {
                if !isScrubbing && duration > 0 {
                    Text("-\(Self.formatTime(remainingSeconds))")
                        .font(.polar(11, weight: .medium).monospacedDigit())
                        .foregroundStyle(colorScheme == .dark ? Color.white.opacity(0.72) : PolarColors.inkSecondary)
                        .shadow(color: colorScheme == .dark ? .black.opacity(0.75) : .clear, radius: 2, y: 1)
                        .environment(\.layoutDirection, .leftToRight)
                        .padding(countdownOnPhysicalLeft ? .leading : .trailing, horizontalInset)
                        .offset(y: -2)
                        .allowsHitTesting(false)
                        .transition(.opacity)
                }
            }
            .overlay(alignment: .topLeading) {
                if isScrubbing && duration > 0 {
                    scrubReadoutPill(width: width)
                        .allowsHitTesting(false)
                        .transition(motionReduced ? .opacity : .opacity.combined(with: .scale(scale: 0.92, anchor: .bottom)))
                }
            }
            .contentShape(Rectangle())
            .highPriorityGesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .local)
                    .updating($dragGestureLive) { _, state, _ in
                        state = true
                    }
                    .onChanged { value in
                        let fraction = min(max(Double(value.location.x / width), 0), 1)
                        if !isScrubbing {
                            onScrubBegin(fraction)
                        } else {
                            onScrubChange(fraction)
                        }
                    }
                    .onEnded { value in
                        let fraction = min(max(Double(value.location.x / width), 0), 1)
                        onScrubEnd(fraction)
                    }
            )
        }
        .frame(height: 28)
        .environment(\.layoutDirection, .leftToRight)
        .animation(PolarMotion.adaptive(PolarMotion.quick, reduced: motionReduced), value: isScrubbing)
        .onChange(of: dragGestureLive) { _, active in
            if !active && isScrubbing {
                onScrubCancel()
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(PolarL10n.string("apple_detail.trailerTimelineAccessibility", defaultValue: "Trailer timeline"))
        .accessibilityValue(
            PolarL10n.format(
                "apple_detail.trailerTimelineValueAccessibility",
                defaultValue: "%1$@ of %2$@, %3$@ remaining",
                Self.formatTime(displayedSeconds),
                Self.formatTime(duration),
                Self.formatTime(remainingSeconds)
            )
        )
        .accessibilityIdentifier("detail.trailerSeekBar")
        .accessibilityAdjustableAction { direction in
            guard duration > 0 else { return }
            let delta = 5.0 / duration
            switch direction {
            case .increment:
                onScrubEnd(min(1, displayedProgress + delta))
            case .decrement:
                onScrubEnd(max(0, displayedProgress - delta))
            @unknown default:
                break
            }
        }
    }

    private func scrubReadoutPill(width: CGFloat) -> some View {
        let pillWidth = max(72, measuredPillWidth)
        let rawX = CGFloat(displayedProgress) * width - pillWidth / 2
        let minX = min(horizontalInset, max(0, width - pillWidth))
        let maxX = max(minX, width - horizontalInset - pillWidth)
        let clampedX = min(max(minX, rawX), maxX)

        return HStack(spacing: 3) {
            Text(Self.formatTime(displayedSeconds))
                .foregroundStyle(colorScheme == .dark ? PolarColors.onArtworkInk : PolarColors.ink)
            Text("/")
                .foregroundStyle(colorScheme == .dark ? PolarColors.onArtworkTertiary : PolarColors.inkTertiary)
            Text(Self.formatTime(duration))
                .foregroundStyle(colorScheme == .dark ? PolarColors.onArtworkSecondary : PolarColors.inkSecondary)
        }
        .font(.polar(11.5, weight: .semibold).monospacedDigit())
        .lineLimit(1)
        .fixedSize()
        .padding(.horizontal, 9)
        .padding(.vertical, 4)
        .background {
            Capsule()
                .fill(colorScheme == .dark ? Color.black.opacity(0.76) : PolarColors.surfaceElevated.opacity(0.95))
                .overlay(
                    Capsule()
                        .strokeBorder(
                            colorScheme == .dark ? Color.white.opacity(0.16) : PolarColors.hairlineStrong,
                            lineWidth: 0.5
                        )
                )
        }
        .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.45 : 0.14), radius: 6, y: 2)
        .onGeometryChange(for: CGFloat.self) { proxy in
            proxy.size.width
        } action: { newWidth in
            if abs(measuredPillWidth - newWidth) > 0.5 {
                measuredPillWidth = newWidth
            }
        }
        .offset(x: clampedX, y: -16)
    }

    private static func formatTime(_ seconds: Double) -> String {
        guard seconds.isFinite, seconds >= 0 else { return "0:00" }
        let total = Int(seconds.rounded(.down))
        let hours = total / 3600
        let mins = (total % 3600) / 60
        let secs = total % 60
        if hours > 0 {
            return String(format: "%d:%02d:%02d", hours, mins, secs)
        }
        return String(format: "%d:%02d", mins, secs)
    }
}

/// Identifiable wrapper so `.fullScreenCover(item:)` never presents a blank trailer modal.
private struct FullTrailerSheetItem: Identifiable {
    let id = UUID()
    let trailer: TrailerVideo
}

/// Full-screen native trailer player modal backed by `AVPlayer` + `VideoPlayer` with error & YouTube fallback.
private struct TrailerPlayerSheet: View {
    let title: String
    let trailer: TrailerVideo
    var youtubeFallbackKey: String? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var player: AVPlayer?
    @State private var failed = false
    @State private var statusObservation: NSKeyValueObservation?

    var body: some View {
        NavigationStack {
            ZStack {
                Color.black.ignoresSafeArea()
                if failed {
                    let validYouTubeKey = youtubeFallbackKey?.trimmingCharacters(in: .whitespacesAndNewlines)
                    let hasYouTubeFallback = !(validYouTubeKey?.isEmpty ?? true)
                    PolarEmptyState(
                        icon: "play.slash",
                        title: PolarL10n.string("apple_detail.couldntPlayTrailerTitle", defaultValue: "Couldn't Play Trailer"),
                        message: PolarL10n.string(
                            "apple_detail.couldntPlayTrailerMessage",
                            defaultValue: "This trailer video couldn't be played inline."
                        ),
                        actionTitle: hasYouTubeFallback
                            ? PolarL10n.string("apple_detail.openOnYouTube", defaultValue: "Open on YouTube")
                            : L10n.Common.close,
                        actionIcon: hasYouTubeFallback ? "arrow.up.right" : "xmark",
                        action: {
                            if let key = validYouTubeKey, !key.isEmpty,
                               let url = URL(string: "https://www.youtube.com/watch?v=\(key)") {
                                openURL(url)
                            }
                            dismiss()
                        }
                    )
                    .padding(.horizontal, 24)
                } else if let player {
                    VideoPlayer(player: player)
                        .ignoresSafeArea(edges: [.bottom, .horizontal])
                } else {
                    PolarSpinner()
                }
            }
            .navigationTitle(trailer.name.isEmpty ? title : trailer.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.Common.done) { dismiss() }
                        .foregroundStyle(PolarColors.onArtworkInk)
                }
            }
            .toolbarBackground(.visible, for: .navigationBar)
            .toolbarBackground(Color.black.opacity(0.75), for: .navigationBar)
        }
        .preferredColorScheme(.dark)
        .onAppear {
            guard let url = URL(string: trailer.url) else {
                failed = true
                return
            }
            #if os(iOS)
            DispatchQueue.global(qos: .utility).async {
                let session = AVAudioSession.sharedInstance()
                try? session.setCategory(.playback, mode: .moviePlayback, options: [])
                try? session.setActive(true)
            }
            #endif
            let item = AVPlayerItem(url: url)
            let p = AVPlayer(playerItem: item)
            statusObservation = item.observe(\.status, options: [.new]) { observed, _ in
                if observed.status == .failed {
                    Task { @MainActor in
                        failed = true
                    }
                }
            }
            player = p
            p.play()
        }
        .onDisappear {
            statusObservation?.invalidate()
            statusObservation = nil
            let oldPlayer = player
            oldPlayer?.pause()
            player = nil
            if let oldPlayer {
                let box = UncheckedPlayerReleaseBox(player: oldPlayer)
                DispatchQueue.global(qos: .utility).async {
                    _ = box.player
                }
            }
        }
    }
}

/// Compact 1–10 star rating sheet wired to `PolarClient.trackersRate`.
private struct TitleRateSheet: View {
    let titleName: String
    let kind: String
    let metaId: String
    @Bindable var model: AppModel
    let onRated: (String, Bool) -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @State private var selectedScore: Int = 8
    @State private var submitting = false

    private var isCompactHeight: Bool { verticalSizeClass == .compact }

    private var linkedTrackers: [TrackerStatusInfo] {
        model.trackers.filter(\.linked)
    }

    var body: some View {
        NavigationStack {
            ScrollView(showsIndicators: false) {
                VStack(spacing: isCompactHeight ? 12 : 20) {
                    Text(titleName)
                        .font(.polar(.headline, weight: .bold))
                        .foregroundStyle(PolarColors.ink)
                        .multilineTextAlignment(.center)
                        .padding(.top, isCompactHeight ? 2 : 8)

                    Text(PolarL10n.format("apple_detail.scoreOutOfTenDisplay", defaultValue: "%1$lld / 10", Int64(selectedScore)))
                        .font(.polar(isCompactHeight ? 30 : 36, weight: .heavy).monospacedDigit())
                        .foregroundStyle(PolarColors.ink)

                    HStack(spacing: 4) {
                        ForEach(1...10, id: \.self) { score in
                            Button {
                                selectedScore = score
                            } label: {
                                Image(systemName: score <= selectedScore ? "star.fill" : "star")
                                    .font(.system(size: 22))
                                    .foregroundStyle(
                                        score <= selectedScore
                                            ? (colorScheme == .light ? Color(polarHex: "#9A7400") : PolarColors.imdbGold)
                                            : PolarColors.inkTertiary
                                    )
                                    .frame(width: 30, height: 44)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(
                                PolarL10n.format("apple_detail.scoreOutOfTenAccessibility", defaultValue: "%1$lld out of 10", Int64(score))
                            )
                        }
                    }
                    .sensoryFeedback(.selection, trigger: selectedScore)

                    if linkedTrackers.isEmpty {
                        Text(
                            PolarL10n.string(
                                "apple_detail.linkTrackersToRateMessage",
                                defaultValue: "Link Trakt, AniList, MAL, or Simkl in Settings → Trackers to sync ratings."
                            )
                        )
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .multilineTextAlignment(.center)
                            .padding(.horizontal, 24)
                    } else {
                        Text(
                            PolarL10n.format(
                                "apple_detail.syncsToTrackers",
                                defaultValue: "Syncs to %1$@.",
                                linkedTrackers.map(\.displayName).joined(separator: ", ")
                            )
                        )
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }

                    Button {
                        Task { await submit() }
                    } label: {
                        HStack(spacing: 8) {
                            if submitting { ProgressView().controlSize(.small) }
                            Text(
                                submitting
                                    ? PolarL10n.string("apple_detail.submitting", defaultValue: "Submitting…")
                                    : PolarL10n.string("apple_detail.submitRating", defaultValue: "Submit Rating")
                            )
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(PolarPrimaryPillButtonStyle())
                    .disabled(submitting || linkedTrackers.isEmpty)
                    .padding(.horizontal, 24)
                }
                .frame(maxWidth: .infinity)
                .padding(.top, isCompactHeight ? 6 : 12)
                .padding(.bottom, 16)
            }
            .polarImmediateScrollTouches()
            .background(PolarColors.sheet.ignoresSafeArea())
            .navigationTitle(PolarL10n.string("apple_detail.rateTitle", defaultValue: "Rate Title"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.Common.cancel) { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
    }

    private func submit() async {
        guard let client = model.client else { return }
        submitting = true
        let synced = await client.trackersRate(kind: kind, metaId: metaId, score10: UInt8(selectedScore))
        submitting = false
        let message = synced > 0
            ? PolarL10n.format(
                "apple_detail.ratedAcrossTrackers",
                defaultValue: "Rated %1$lld/10 across %2$lld trackers.",
                Int64(selectedScore),
                Int64(synced)
            )
            : PolarL10n.string("apple_detail.couldntSubmitRating", defaultValue: "Couldn't submit rating to linked trackers.")
        onRated(message, synced > 0)
        dismiss()
    }
}

/// Lookup handle for presenting a Person Detail sheet from tappable cast/crew credits.
private struct PersonLookupRef: Identifiable {
    let tmdbId: UInt64
    let name: String
    var id: UInt64 { tmdbId }
}

/// Native Person detail sheet powered by `PolarClient.person(tmdbId:)` (`src/screens/Person.tsx`).
private struct PersonDetailSheet: View {
    enum DepartmentFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case acting = "Acting"
        case directing = "Directing"
        case writing = "Writing"
        var id: String { rawValue }

        var localizedLabel: String {
            switch self {
            case .all: PolarL10n.string("apple_detail.filterAll", defaultValue: "All")
            case .acting: PolarL10n.string("apple_detail.departmentActing", defaultValue: "Acting")
            case .directing: PolarL10n.string("apple_detail.departmentDirecting", defaultValue: "Directing")
            case .writing: PolarL10n.string("apple_detail.departmentWriting", defaultValue: "Writing")
            }
        }
    }

    enum KindFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case movie = "Movies"
        case series = "Series"
        var id: String { rawValue }

        var localizedLabel: String {
            switch self {
            case .all: PolarL10n.string("apple_detail.filterAll", defaultValue: "All")
            case .movie: L10n.Nav.movies
            case .series: L10n.Nav.series
            }
        }
    }

    let tmdbId: UInt64
    let fallbackName: String
    @Bindable var model: AppModel
    let onSelectCard: (Card) -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @State private var info: PersonPageInfo?
    @State private var loading = true
    @State private var errorMessage: String?
    @State private var expandBio = false
    @State private var department: DepartmentFilter = .all
    @State private var kindFilter: KindFilter = .all
    @State private var expandedSections: Set<String> = []

    private var isRegular: Bool { horizontalSizeClass == .regular && verticalSizeClass != .compact }

    private func roleMap(for info: PersonPageInfo) -> [String: PersonRoleInfo] {
        var out: [String: PersonRoleInfo] = [:]
        for r in info.roles {
            out["\(r.list)|\(r.id)"] = r
            if out[r.id] == nil { out[r.id] = r }
        }
        return out
    }

    private func filtered(_ cards: [Card]) -> [Card] {
        switch kindFilter {
        case .all: return cards
        case .movie: return cards.filter { $0.kind == "movie" }
        case .series: return cards.filter { $0.kind == "series" }
        }
    }

    private func availableDepartments(for info: PersonPageInfo) -> [DepartmentFilter] {
        var opts: [DepartmentFilter] = [.all]
        if !info.acting.isEmpty { opts.append(.acting) }
        if !info.directing.isEmpty { opts.append(.directing) }
        if !info.writing.isEmpty { opts.append(.writing) }
        return opts
    }

    var body: some View {
        let showingPersonSkeleton = loading && info == nil
        NavigationStack {
            ScrollView(showsIndicators: false) {
                ZStack(alignment: .topLeading) {
                    if showingPersonSkeleton {
                        VStack(alignment: .leading, spacing: 18) {
                            HStack(spacing: 14) {
                                PolarSkeleton(cornerRadius: 42, staggerIndex: 0).frame(width: 84, height: 84)
                                VStack(alignment: .leading, spacing: 8) {
                                    PolarSkeleton(cornerRadius: 0, staggerIndex: 1).frame(width: 180, height: 18)
                                    PolarSkeleton(cornerRadius: 0, staggerIndex: 2).frame(width: 120, height: 12)
                                }
                            }
                            PolarSkeleton(cornerRadius: 0, staggerIndex: 3).frame(height: 70)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .transition(.opacity)
                    } else if let errorMessage, info == nil {
                        PolarErrorState(
                            title: PolarL10n.string("apple_detail.couldntLoadPersonTitle", defaultValue: "Couldn't Load Person"),
                            message: errorMessage,
                            onRetry: { Task { await load() } }
                        )
                        .transition(.opacity)
                    } else if let info {
                        let roles = roleMap(for: info)
                        let depts = availableDepartments(for: info)

                        VStack(alignment: .leading, spacing: 18) {
                            HStack(alignment: .top, spacing: 14) {
                                PortraitAvatarView(
                                    url: info.photo,
                                    size: 84,
                                    fallbackInitial: String(info.name.prefix(1)).uppercased()
                                )

                                VStack(alignment: .leading, spacing: 4) {
                                    Text(info.name)
                                        .font(.polar(22, weight: .bold))
                                        .foregroundStyle(PolarColors.ink)
                                    if let dept = info.knownFor, !dept.isEmpty {
                                        Text(Self.knownForDepartmentLabel(dept))
                                            .font(.polar(.subheadline, weight: .semibold))
                                            .foregroundStyle(PolarColors.inkSecondary)
                                    }
                                    let dates: String? = {
                                        switch (info.born?.isEmpty == false ? info.born : nil, info.died?.isEmpty == false ? info.died : nil) {
                                        case let (b?, d?): return "\(b) – \(d)"
                                        case let (b?, nil): return PolarL10n.format("apple_detail.personBorn", defaultValue: "Born %1$@", b)
                                        case let (nil, d?): return PolarL10n.format("apple_detail.personDied", defaultValue: "Died %1$@", d)
                                        case (nil, nil): return nil
                                        }
                                    }()
                                    let life = [dates, info.birthplace].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
                                    if !life.isEmpty {
                                        Text(life)
                                            .font(.polar(.caption))
                                            .foregroundStyle(PolarColors.inkSecondary)
                                    }
                                }
                            }

                            if let bio = info.biography, !bio.isEmpty {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(bio)
                                        .polarText(.body)
                                        .foregroundStyle(PolarColors.ink.opacity(0.9))
                                        .lineLimit(expandBio ? nil : 4)
                                    if bio.count > 180 {
                                        Button(
                                            expandBio
                                                ? PolarL10n.string("apple_detail.less", defaultValue: "Less")
                                                : PolarL10n.string("apple_detail.ellipsisMore", defaultValue: "… more")
                                        ) {
                                            withAnimation(reduceMotion ? nil : PolarMotion.quick) { expandBio.toggle() }
                                        }
                                        .font(.polar(13, weight: .semibold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .frame(minHeight: 44, alignment: .leading)
                                        .contentShape(Rectangle())
                                    }
                                }
                            }

                            if depts.count > 2 || !(info.acting.isEmpty && info.directing.isEmpty && info.writing.isEmpty) {
                                ScrollView(.horizontal, showsIndicators: false) {
                                    HStack(spacing: 8) {
                                        if depts.count > 2 {
                                            ForEach(depts) { dept in
                                                PolarChip(dept.localizedLabel, selected: department == dept) {
                                                    withAnimation(reduceMotion ? nil : PolarMotion.snappy) { department = dept }
                                                }
                                            }
                                            Rectangle().fill(PolarColors.hairline).frame(width: 1, height: 22).padding(.horizontal, 2)
                                        }
                                        ForEach(KindFilter.allCases) { kind in
                                            PolarChip(kind.localizedLabel, selected: kindFilter == kind) {
                                                withAnimation(reduceMotion ? nil : PolarMotion.snappy) { kindFilter = kind }
                                            }
                                        }
                                    }
                                }
                                .polarImmediateScrollTouches()
                            }

                            let acting = (department == .all || department == .acting) ? filtered(info.acting) : []
                            let directing = (department == .all || department == .directing) ? filtered(info.directing) : []
                            let writing = (department == .all || department == .writing) ? filtered(info.writing) : []

                            if acting.isEmpty && directing.isEmpty && writing.isEmpty {
                                PolarEmptyState(
                                    icon: "film",
                                    title: PolarL10n.string("apple_detail.noMatchingCreditsTitle", defaultValue: "No Matching Credits"),
                                    message: PolarL10n.string(
                                        "apple_detail.noMatchingCreditsMessage",
                                        defaultValue: "Try clearing the department or type filter to see all credits."
                                    ),
                                    compact: true,
                                    actionTitle: PolarL10n.string("apple_detail.showAll", defaultValue: "Show All"),
                                    action: {
                                        department = .all
                                        kindFilter = .all
                                    }
                                )
                            } else {
                                if !acting.isEmpty {
                                    filmographySection(DepartmentFilter.acting.localizedLabel, listKey: "acting", cards: acting, roles: roles)
                                }
                                if !directing.isEmpty {
                                    filmographySection(DepartmentFilter.directing.localizedLabel, listKey: "directing", cards: directing, roles: roles)
                                }
                                if !writing.isEmpty {
                                    filmographySection(DepartmentFilter.writing.localizedLabel, listKey: "writing", cards: writing, roles: roles)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .transition(.opacity)
                    }
                }
                .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: showingPersonSkeleton)
                .padding(isRegular ? 24 : 16)
            }
            .scrollDisabled(showingPersonSkeleton)
            .polarImmediateScrollTouches()
            .background(PolarColors.sheet.ignoresSafeArea())
            .navigationTitle(info?.name ?? fallbackName)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(L10n.Common.done) { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
        .task(id: tmdbId) {
            await load()
        }
    }

    private static func knownForDepartmentLabel(_ raw: String) -> String {
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "acting": return DepartmentFilter.acting.localizedLabel
        case "directing": return DepartmentFilter.directing.localizedLabel
        case "writing": return DepartmentFilter.writing.localizedLabel
        case "production": return PolarL10n.string("apple_detail.departmentProduction", defaultValue: "Production")
        default: return raw
        }
    }

    private func filmographySection(_ heading: String, listKey: String, cards: [Card], roles: [String: PersonRoleInfo]) -> some View {
        let cols = [GridItem(.adaptive(minimum: isRegular ? 140 : 104), spacing: isRegular ? 14 : 10)]
        let isExpanded = expandedSections.contains(listKey)
        let displayedCards = isExpanded ? cards : Array(cards.prefix(30))

        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(
                    PolarL10n.format(
                        "apple_detail.sectionCountHeader",
                        defaultValue: "%1$@ (%2$@)",
                        heading,
                        PolarL10n.shared.formatNumber(cards.count)
                    )
                )
                    .polarText(.section)
                    .foregroundStyle(PolarColors.ink)
                Spacer()
            }
            LazyVGrid(columns: cols, spacing: isRegular ? 14 : 10) {
                ForEach(displayedCards, id: \.id) { item in
                    let role = roles["\(listKey)|\(item.id)"] ?? roles[item.id]
                    let roleSubtitle: String? = {
                        var parts: [String] = []
                        if let name = role?.name, !name.isEmpty { parts.append(name) }
                        if let eps = role?.episodes, eps > 0 {
                            parts.append(
                                PolarL10n.format("apple_detail.episodeCountShort", defaultValue: "%1$lld eps", Int64(eps))
                            )
                        }
                        return parts.isEmpty ? nil : parts.joined(separator: " · ")
                    }()
                    Button {
                        onSelectCard(item)
                    } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            PolarImage(url: item.poster ?? item.background, maxPixelSize: 300)
                                .aspectRatio(2.0 / 3.0, contentMode: .fill)
                                .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                                        .strokeBorder(PolarColors.ink.opacity(0.07), lineWidth: 0.5)
                                )
                            Text(item.name)
                                .font(.polar(12, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                            if let roleSubtitle {
                                Text(roleSubtitle)
                                    .font(.polar(11))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .lineLimit(1)
                            }
                        }
                    }
                    .buttonStyle(PosterPressStyle())
                    #if os(iOS)
                    .hoverEffect(.highlight)
                    #endif
                    .contextMenu {
                        Button {
                            onSelectCard(item)
                        } label: {
                            Label(PolarL10n.string("apple_detail.openTitle", defaultValue: "Open Title"), systemImage: "info.circle")
                        }
                        Button {
                            model.toggleLibrary(card: item)
                        } label: {
                            Label(
                                model.isSaved(item.id)
                                    ? PolarL10n.string("apple_detail.removeFromMyList", defaultValue: "Remove from My List")
                                    : PolarL10n.string("apple_detail.addToMyList", defaultValue: "Add to My List"),
                                systemImage: model.isSaved(item.id) ? "bookmark.slash" : "bookmark"
                            )
                        }
                    }
                }
            }

            if cards.count > 30 {
                Button {
                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                        if isExpanded {
                            expandedSections.remove(listKey)
                        } else {
                            expandedSections.insert(listKey)
                        }
                    }
                } label: {
                    Text(
                        isExpanded
                            ? PolarL10n.string("apple_detail.showFewer", defaultValue: "Show Fewer")
                            : PolarL10n.format("apple_detail.showAllParensCount", defaultValue: "Show All (%1$lld)", Int64(cards.count))
                    )
                        .font(.polar(14, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .frame(maxWidth: .infinity)
                        .frame(height: 44)
                        .background(PolarColors.fill3, in: Capsule())
                        .contentShape(Capsule())
                }
                .buttonStyle(PolarPressStyle())
                .padding(.top, 4)
            }
        }
    }

    private func load() async {
        guard let client = model.client else { return }
        let viewing = ViewingLimit.active(for: model)
        loading = true
        errorMessage = nil
        do {
            let fetched = try await client.person(tmdbId: tmdbId)
            guard !Task.isCancelled else { return }
            if viewing.isRestricted {
                let acting = await ViewingLimitCertificationResolver.shared.filterCards(fetched.acting, limit: viewing, client: client)
                let directing = await ViewingLimitCertificationResolver.shared.filterCards(fetched.directing, limit: viewing, client: client)
                let writing = await ViewingLimitCertificationResolver.shared.filterCards(fetched.writing, limit: viewing, client: client)
                guard !Task.isCancelled else { return }
                info = PersonPageInfo(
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
                info = fetched
            }
        } catch {
            if !Task.isCancelled {
                errorMessage = error.localizedDescription
            }
        }
        loading = false
    }
}

/// An anime's Details tab (`AnimeTitle.tsx`: AnimeCharacters + AnimeDetails): characters and their voices
/// (with JA / EN toggle and top-aligned portraits), AniList metadata, un-capped tag expansion, and links out.
struct AnimeDetailsPanel: View {
    let anime: AnimeCard?
    let details: AnimeDetailsInfo?
    let title: Title?
    var showAllTags: Bool = false
    var loading: Bool = false

    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.openURL) private var openURL
    @State private var revealTags = false
    @State private var preferEnglishVA = false

    private var hasBothVoiceLanguages: Bool {
        guard let chars = details?.characters else { return false }
        let hasJa = chars.contains { $0.voiceJaName != nil || $0.voiceJaImage != nil }
        let hasEn = chars.contains { $0.voiceEnName != nil || $0.voiceEnImage != nil }
        return hasJa && hasEn
    }

    var body: some View {
        let showingDetailsSkeleton = loading && details == nil
        ZStack(alignment: .topLeading) {
            if showingDetailsSkeleton {
                VStack(alignment: .leading, spacing: 12) {
                    PolarSkeleton(cornerRadius: 0, staggerIndex: 0).frame(width: 180, height: 18)
                    HStack(spacing: 12) {
                        ForEach(0..<3, id: \.self) { idx in
                            PolarSkeleton(cornerRadius: 0, staggerIndex: 1 + idx).frame(width: 92, height: 124)
                        }
                    }
                    PolarSkeleton(cornerRadius: 0, staggerIndex: 4).frame(height: 110)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .transition(.opacity)
            } else {
                VStack(alignment: .leading, spacing: 22) {
                    if let chars = details?.characters, !chars.isEmpty {
                        VStack(alignment: .leading, spacing: 10) {
                            HStack(alignment: .center) {
                                Text(PolarL10n.string("apple_detail.charactersAndVoiceActors", defaultValue: "Characters & Voice Actors"))
                                    .font(.polar(17, weight: .bold))
                                    .foregroundStyle(PolarColors.ink)
                                Spacer()
                                if hasBothVoiceLanguages {
                                    HStack(spacing: 4) {
                                        vaLangChip(
                                            "JA",
                                            accessibilityLabel: PolarL10n.shared.languageDisplayName(for: "ja"),
                                            selected: !preferEnglishVA
                                        ) {
                                            withAnimation(reduceMotion ? nil : PolarMotion.quick) { preferEnglishVA = false }
                                        }
                                        vaLangChip(
                                            "EN",
                                            accessibilityLabel: PolarL10n.shared.languageDisplayName(for: "en"),
                                            selected: preferEnglishVA
                                        ) {
                                            withAnimation(reduceMotion ? nil : PolarMotion.quick) { preferEnglishVA = true }
                                        }
                                    }
                                }
                            }

                            ScrollView(.horizontal, showsIndicators: false) {
                                LazyHStack(alignment: .top, spacing: 12) {
                                    ForEach(chars.prefix(24), id: \.id) { ch in
                                        let vaImage = preferEnglishVA ? (ch.voiceEnImage ?? ch.voiceJaImage) : (ch.voiceJaImage ?? ch.voiceEnImage)
                                        let vaName = preferEnglishVA ? (ch.voiceEnName ?? ch.voiceJaName) : (ch.voiceJaName ?? ch.voiceEnName)
                                        VStack(alignment: .leading, spacing: 4) {
                                            ZStack(alignment: .bottomTrailing) {
                                                PortraitCardImageView(
                                                    url: ch.image,
                                                    width: 92,
                                                    height: 124,
                                                    cornerRadius: PolarRadii.poster
                                                )
                                                if let vaImage {
                                                    PortraitAvatarView(
                                                        url: vaImage,
                                                        size: 32,
                                                        fallbackInitial: String((vaName ?? "?").prefix(1)).uppercased()
                                                    )
                                                    .overlay(Circle().strokeBorder(PolarColors.titlePage, lineWidth: 2))
                                                    .padding(4)
                                                }
                                            }
                                            Text(ch.name)
                                                .font(.polar(12, weight: .semibold))
                                                .foregroundStyle(PolarColors.ink)
                                                .lineLimit(1)
                                                .padding(.top, 2)
                                            if let vaName {
                                                Text(vaName)
                                                    .font(.polar(11))
                                                    .foregroundStyle(PolarColors.inkSecondary)
                                                    .lineLimit(1)
                                            }
                                            Text(Self.characterRoleLabel(ch.role))
                                                .font(.polar(10, weight: .semibold))
                                                .foregroundStyle(PolarColors.inkTertiary)
                                        }
                                        .frame(width: 92, alignment: .leading)
                                    }
                                }
                            }
                            .polarImmediateScrollTouches()
                        }
                    }

                    let facts = factRows
                    if !facts.isEmpty {
                        VStack(alignment: .leading, spacing: 0) {
                            ForEach(facts, id: \.0) { label, value in
                                HStack(alignment: .firstTextBaseline) {
                                    Text(label)
                                        .font(.polar(14))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                    Spacer(minLength: 12)
                                    Text(value)
                                        .font(.polar(14, weight: .semibold).monospacedDigit())
                                        .foregroundStyle(PolarColors.ink)
                                        .multilineTextAlignment(.trailing)
                                }
                                .padding(.vertical, 10)
                                Rectangle().fill(PolarColors.hairline).frame(height: 0.5)
                            }
                        }
                    }

                    if let tags = details?.tags, !tags.isEmpty {
                        let showingAll = showAllTags || revealTags
                        let shownTags = showingAll ? tags : Array(tags.prefix(8))
                        VStack(alignment: .leading, spacing: 10) {
                            HStack {
                                Text(PolarL10n.string("apple_detail.tags", defaultValue: "Tags"))
                                    .font(.polar(17, weight: .bold))
                                    .foregroundStyle(PolarColors.ink)
                                Spacer()
                                if tags.count > 8 && !showAllTags {
                                    Button(
                                        revealTags
                                            ? PolarL10n.string("apple_detail.showFewerLower", defaultValue: "Show fewer")
                                            : PolarL10n.format("apple_detail.showAllLowerParensCount", defaultValue: "Show all (%1$lld)", Int64(tags.count))
                                    ) {
                                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                            revealTags.toggle()
                                        }
                                    }
                                    .font(.polar(13, weight: .semibold))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .frame(minHeight: 44)
                                    .contentShape(Rectangle())
                                }
                            }
                            FlowLayout(spacing: 6) {
                                ForEach(shownTags, id: \.self) { tag in
                                    Text(tag)
                                        .font(.polar(12, weight: .medium))
                                        .foregroundStyle(PolarColors.ink.opacity(0.85))
                                        .padding(.horizontal, 10)
                                        .padding(.vertical, 5)
                                        .background(PolarColors.fill2, in: Capsule())
                                }
                            }
                        }
                    }

                    let externalLinks = animeExternalLinks
                    if !externalLinks.isEmpty {
                        HStack(spacing: 8) {
                            ForEach(externalLinks, id: \.label) { item in
                                PolarChip(item.label, systemImage: "arrow.up.right") {
                                    openURL(item.url)
                                }
                            }
                        }
                    }

                    if details == nil && anime == nil && !loading {
                        Text(PolarL10n.string("apple_detail.noDetailsKnownYet", defaultValue: "No details known yet."))
                            .font(.polar(.subheadline))
                            .foregroundStyle(PolarColors.inkTertiary)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .transition(.opacity)
            }
        }
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: showingDetailsSkeleton)
    }

    private func vaLangChip(_ label: String, accessibilityLabel: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.polar(12, weight: .semibold))
                .foregroundStyle(selected ? PolarColors.pillInk : PolarColors.inkSecondary)
                .padding(.horizontal, 10)
                .frame(minHeight: 28)
                .background(selected ? PolarColors.pillLight : PolarColors.fill2, in: Capsule())
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(accessibilityLabel)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private static func characterRoleLabel(_ raw: String) -> String {
        switch raw.uppercased() {
        case "MAIN": return PolarL10n.string("apple_detail.characterRoleMain", defaultValue: "Main")
        case "SUPPORTING": return PolarL10n.string("apple_detail.characterRoleSupporting", defaultValue: "Supporting")
        case "BACKGROUND": return PolarL10n.string("apple_detail.characterRoleBackground", defaultValue: "Background")
        default: return raw.capitalized
        }
    }

    private static func animeSeasonLabel(_ raw: String) -> String {
        switch raw.uppercased() {
        case "WINTER": return PolarL10n.string("apple_detail.seasonWinter", defaultValue: "Winter")
        case "SPRING": return PolarL10n.string("apple_detail.seasonSpring", defaultValue: "Spring")
        case "SUMMER": return PolarL10n.string("apple_detail.seasonSummer", defaultValue: "Summer")
        case "FALL": return PolarL10n.string("apple_detail.seasonFall", defaultValue: "Fall")
        default: return raw.capitalized
        }
    }

    private static func animeSourceLabel(_ raw: String) -> String {
        switch raw.uppercased() {
        case "MANGA": return PolarL10n.string("apple_detail.animeSourceManga", defaultValue: "Manga")
        case "LIGHT_NOVEL": return PolarL10n.string("apple_detail.animeSourceLightNovel", defaultValue: "Light Novel")
        case "ORIGINAL": return PolarL10n.string("apple_detail.animeSourceOriginal", defaultValue: "Original")
        case "VISUAL_NOVEL": return PolarL10n.string("apple_detail.animeSourceVisualNovel", defaultValue: "Visual Novel")
        case "VIDEO_GAME": return PolarL10n.string("apple_detail.animeSourceVideoGame", defaultValue: "Video Game")
        case "WEB_NOVEL": return PolarL10n.string("apple_detail.animeSourceWebNovel", defaultValue: "Web Novel")
        case "NOVEL": return PolarL10n.string("apple_detail.animeSourceNovel", defaultValue: "Novel")
        case "OTHER": return PolarL10n.string("apple_detail.animeSourceOther", defaultValue: "Other")
        default: return raw.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }

    private var animeExternalLinks: [(label: String, url: URL)] {
        var links: [(String, URL)] = []
        if let al = details?.anilistId ?? anime?.anilistId,
           let url = URL(string: "https://anilist.co/anime/\(al)") {
            links.append(("AniList", url))
        }
        if let mal = details?.malId ?? anime?.malId,
           let url = URL(string: "https://myanimelist.net/anime/\(mal)") {
            links.append(("MyAnimeList", url))
        }
        return links
    }

    private var factRows: [(String, String)] {
        var rows: [(String, String)] = []
        if let f = details?.format ?? anime?.format {
            rows.append((PolarL10n.string("apple_detail.metaFormat", defaultValue: "Format"), TitleDetailView.formatLabel(f)))
        }
        if let e = details?.episodes ?? anime?.episodes {
            rows.append((L10n.Detail.episodes, PolarL10n.shared.formatNumber(Int(e))))
        }
        if let d = details?.duration ?? anime?.duration {
            rows.append((PolarL10n.string("apple_detail.metaEpisodeLength", defaultValue: "Episode Length"), L10n.Media.runtimeMinutes(minutes: Int(d))))
        }
        if let s = details?.status ?? anime?.status {
            rows.append((PolarL10n.string("apple_detail.metaStatus", defaultValue: "Status"), TitleDetailView.statusLabel(s)))
        }
        if let season = details?.season, let year = details?.seasonYear {
            rows.append((
                PolarL10n.string("apple_detail.metaSeason", defaultValue: "Season"),
                PolarL10n.format("apple_detail.animeSeasonYear", defaultValue: "%1$@ %2$lld", Self.animeSeasonLabel(season), Int64(year))
            ))
        } else if let year = details?.seasonYear ?? anime?.year {
            rows.append((PolarL10n.string("apple_detail.metaYear", defaultValue: "Year"), "\(year)"))
        }
        if let src = details?.source {
            rows.append((PolarL10n.string("apple_detail.sourceOrigin", defaultValue: "Source"), Self.animeSourceLabel(src)))
        }
        if let studios = details?.studios, !studios.isEmpty {
            rows.append((L10n.Anime.studios, studios.prefix(3).joined(separator: ", ")))
        }
        if let score = details?.averageScore {
            rows.append((PolarL10n.string("apple_detail.metaAniListScore", defaultValue: "AniList Score"), "\(score)%"))
        }
        if let fav = details?.favourites {
            rows.append((PolarL10n.string("apple_detail.metaFavourites", defaultValue: "Favourites"), PolarL10n.shared.formatNumber(Int(fav))))
        }
        return rows
    }
}

/// Wraps chips onto as many lines as they need, vertically centering items within each row.
struct FlowLayout: Layout {
    var spacing: CGFloat = 6

    private struct PlacedItem {
        let index: Int
        let x: CGFloat
        let y: CGFloat
        let size: CGSize
    }

    private struct Arrangement {
        let items: [PlacedItem]
        let size: CGSize
    }

    private func arrange(maxWidth: CGFloat, subviews: Subviews) -> Arrangement {
        let limit = maxWidth.isFinite ? max(0, maxWidth) : CGFloat.infinity
        var rows: [[(index: Int, x: CGFloat, size: CGSize)]] = []
        var currentRow: [(index: Int, x: CGFloat, size: CGSize)] = []
        var x: CGFloat = 0
        var widest: CGFloat = 0

        for (index, view) in subviews.enumerated() {
            let size = view.sizeThatFits(.unspecified)
            if !currentRow.isEmpty && x + size.width > limit + 0.5 {
                rows.append(currentRow)
                currentRow = []
                x = 0
            }
            currentRow.append((index: index, x: x, size: size))
            x += size.width + spacing
            widest = max(widest, x - spacing)
        }
        if !currentRow.isEmpty {
            rows.append(currentRow)
        }

        var placed: [PlacedItem] = []
        placed.reserveCapacity(subviews.count)
        var y: CGFloat = 0
        for (rowIdx, row) in rows.enumerated() {
            if rowIdx > 0 { y += spacing }
            let rowHeight = row.map(\.size.height).max() ?? 0
            for item in row {
                let centeredY = y + (rowHeight - item.size.height) / 2
                placed.append(PlacedItem(index: item.index, x: item.x, y: centeredY, size: item.size))
            }
            y += rowHeight
        }

        let finalWidth = limit.isFinite ? min(widest, limit) : widest
        return Arrangement(items: placed, size: CGSize(width: finalWidth, height: y))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(maxWidth: proposal.width ?? .infinity, subviews: subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let result = arrange(maxWidth: bounds.width, subviews: subviews)
        for item in result.items {
            subviews[item.index].place(
                at: CGPoint(x: bounds.minX + item.x, y: bounds.minY + item.y),
                proposal: ProposedViewSize(item.size)
            )
        }
    }
}
