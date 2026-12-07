import AVKit
import PolarKit
import SwiftUI

/// The title sheet's body (`src/phone/TitleBody.tsx`, and `AnimeTitle.tsx` for anime): the art or trailer
/// pinned across the top with Close/Back on it, then, scrolling beneath over a deep dark surface, the logo/name
/// and facts, Play (or Resume) and state-aware Download across the width, where you are, what it's about, who's
/// in it, a row of actions, then tabs: Episodes, More Like This, Details (anime), and Trailers.
struct TitleDetailView: View {
    enum DetailTab: String, Identifiable {
        case episodes = "Episodes"
        case collection = "Collection"
        case moreLikeThis = "More Like This"
        case details = "Details"
        case trailers = "Trailers & More"
        var id: String { rawValue }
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

    @Environment(\.titleDrawer) private var drawer
    /// The sheet's motion is over: the tab's content (most of the page) is built only then.
    @Environment(\.drawerSettled) private var settled
    @Environment(\.motionReduced) private var motionReduced
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.polarAccent) private var accent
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
    @State private var expandOverview = false
    @State private var expandCast = false
    @State private var sourceSheet: SourceSheetRequest?
    @State private var sourceSheetDownloadOnly = false
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var offlinePlayback: PlaybackSessionRequest?
    @State private var showingPlaylistPicker = false
    @State private var showingFullTrailer = false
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
    @State private var batchNotice: String?
    @State private var ratingNotice: String?
    @State private var saveHaptic = 0
    @State private var loadingMeta = true
    @State private var isScrollAtTop = true
    @State private var isDraggingSheet = false
    @State private var headerDragActive = false

    // Inline muted backdrop trailer preview
    @State private var backdropPlayer: AVPlayer?
    @State private var backdropTrailerMuted = true
    @State private var backdropTrailerEnded = false
    @State private var trailerEndObserver: NSObjectProtocol?
    @State private var isDisappeared = false

    private enum ViewingLimitVerdict: Equatable {
        case show
        case wait
        case hide
    }

    @State private var viewingLimitVerdict: ViewingLimitVerdict = .show

    private var activeViewingLimit: ViewingLimit {
        ViewingLimit.active(for: model)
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

    private var isContinuousAnime: Bool {
        AnimeContinuousOrder.isContinuousLongAnime(
            episodes: title?.episodes ?? [],
            isAnime: isAnime,
            animeSeasons: animeIdentity?.seasons ?? []
        )
    }

    private var continuousChunks: (groups: [EpisodeChunkGroup], absoluteNumbers: [String: UInt32], groupOf: [String: Int]) {
        AnimeContinuousOrder.chunkGroups(episodes: title?.episodes ?? [])
    }

    private var activeDownloadBatch: (label: String, episodes: [Episode]) {
        if isContinuousAnime {
            let chunks = continuousChunks
            if let active = chunks.groups.first(where: { $0.id == selectedChunkId }) ?? chunks.groups.first {
                return (active.label, active.episodes)
            }
        }
        return (selectedSeason == 0 ? "Specials" : "Season \(selectedSeason)", seasonEpisodes)
    }

    private func episodeDisplayCode(season: UInt32, episode: UInt32, videoId: String) -> String {
        if season == 0 { return "Special \(episode)" }
        if isContinuousAnime, let abs = continuousChunks.absoluteNumbers[videoId] {
            return "Episode \(abs)"
        }
        return "S\(season):E\(episode)"
    }

    private var ratingGrid: RatingGridModel {
        RatingGridModel(episodes: title?.episodes ?? [], ratings: episodeRatings)
    }

    private var hasRatingsGrid: Bool {
        model.settings.ratingsEnabled && isSeries && !episodeRatings.isEmpty && ratingGrid.worthShowing
    }

    private var hasTrailersTab: Bool {
        trailer != nil || richInfo?.trailerYtId != nil || !(richInfo?.extras.isEmpty ?? true)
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

    private var seasons: [UInt32] {
        guard let episodes = title?.episodes, !episodes.isEmpty else { return [] }
        var seen = Set<UInt32>()
        var ordered: [UInt32] = []
        for ep in episodes where seen.insert(ep.season).inserted {
            ordered.append(ep.season)
        }
        return ordered
    }

    private var seasonEpisodes: [Episode] {
        (title?.episodes ?? []).filter { $0.season == selectedSeason }
    }

    private var estimatedRuntimeSeconds: Double? {
        polarParseRuntimeSeconds(title?.runtime)
    }

    private var runtimeLabel: String? {
        if let rt = title?.runtime, !rt.isEmpty { return rt }
        if let d = anime?.duration ?? animeDetails?.duration { return "\(d)m" }
        return nil
    }

    private var anyModalPresented: Bool {
        sourceSheet != nil || offlinePlayback != nil || showingRatings || showingFullTrailer || showingPlaylistPicker || showingRateSheet || selectedPersonRef != nil || showingWatchParty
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
        return (r.position / r.duration) >= PolarWatched.threshold
    }

    private var shareItem: String {
        if card.id.hasPrefix("tt") {
            return "\(activeCard.name) — https://www.imdb.com/title/\(card.id)/"
        }
        if let year = activeCard.releaseInfo?.firstMatch(of: /\d{4}/).map({ String($0.output) }) {
            return "\(activeCard.name) (\(year))"
        }
        return activeCard.name
    }

    private var sheetBackground: Color {
        colorScheme == .light ? PolarColors.surface : PolarColors.canvas
    }

    var body: some View {
        GeometryReader { geo in
            let headerHeight = min(max(144, geo.size.width * 9.0 / 16.0), max(164, geo.size.height * 0.40))
            if activeViewingLimit.isRestricted && viewingLimitVerdict == .hide {
                restrictedTitleView
            } else if activeViewingLimit.isRestricted && viewingLimitVerdict == .wait {
                VStack(spacing: 0) {
                    if inDrawer {
                        restrictedTopBar
                    }
                    Spacer()
                    ProgressView()
                        .tint(PolarColors.ink)
                    Spacer()
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(sheetBackground.ignoresSafeArea())
            } else {
                VStack(spacing: 0) {
                    pinnedMediaHeader(height: headerHeight)

                    detailScrollView
                }
                .background(sheetBackground.ignoresSafeArea())
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .fullScreenCover(item: $sourceSheet, onDismiss: {
            sourceSheetDownloadOnly = false
            if openSettingsAfterSourcesDismiss {
                openSettingsAfterSourcesDismiss = false
                model.showingSettings = true
            }
            Task { await refreshProgressAndPlayTarget() }
        }) { request in
            SourcesOverlayView(
                request: request,
                model: model,
                downloadOnly: sourceSheetDownloadOnly,
                onRequestSettings: { openSettingsAfterSourcesDismiss = true }
            )
            .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .fullScreenCover(isPresented: $showingRatings, onDismiss: {
            if let ep = pendingRatingsEpisode {
                pendingRatingsEpisode = nil
                openEpisode(ep)
            }
        }) {
            EpisodeRatingsOverlay(
                showName: displayedTitle,
                grid: ratingGrid,
                deferOpenToPresenter: true,
                onOpen: { ep in pendingRatingsEpisode = ep }
            )
            .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .fullScreenCover(isPresented: $showingFullTrailer) {
            if let trailer {
                TrailerPlayerSheet(title: displayedTitle, trailer: trailer)
            }
        }
        .sheet(isPresented: $showingPlaylistPicker) {
            PlaylistPickerSheet(card: activeCard, model: model)
                .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .sheet(isPresented: $showingRateSheet) {
            TitleRateSheet(
                titleName: displayedTitle,
                kind: activeCard.kind,
                metaId: card.id,
                model: model
            ) { message in
                ratingNotice = message
            }
            .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .sheet(isPresented: $showingWatchParty) {
            WatchPartySheetView(
                model: model,
                currentMedia: currentPartyMedia,
                currentPosition: playTarget?.resumeAt ?? 0,
                currentPaused: true
            )
            .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .sheet(item: $selectedPersonRef) { personRef in
            PersonDetailSheet(
                tmdbId: personRef.tmdbId,
                fallbackName: personRef.name,
                model: model
            ) { tappedCard in
                selectedPersonRef = nil
                if inDrawer {
                    drawer?.push(card: tappedCard)
                } else {
                    drawer?.open(card: tappedCard)
                }
            }
            .preferredColorScheme(model.settings.resolvedColorScheme)
        }
        .fullScreenCover(item: $offlinePlayback, onDismiss: {
            Task { await refreshProgressAndPlayTarget() }
        }) { playback in
            PlayerView(request: playback, model: model)
        }
        .confirmationDialog("Delete Offline Download?", isPresented: $confirmingPrimaryDownloadDelete, titleVisibility: .visible) {
            Button("Delete Download", role: .destructive) {
                model.deleteDownload(id: primaryVideoId)
            }
            Button("Cancel", role: .cancel) {}
        }
        .task(id: "\(card.id)|\(model.accountStatus.activeProfileId ?? "")|\(activeViewingLimit.cacheKey)") {
            selectedTab = isSeries ? .episodes : .moreLikeThis
            await loadDetails()
        }
        .task(id: "\(activeCard.id)|\(ratings?.rated ?? "")|\(model.accountStatus.activeProfileId ?? "")|\(activeViewingLimit.cacheKey)") {
            await evaluateViewingLimit()
        }
        .task(id: "\(card.id)|\(selectedSeason)|\(isContinuousAnime)|\(animeIdentity?.malId ?? 0)") {
            await loadFlags(for: selectedSeason)
        }
        .onChange(of: model.continueWatching) { _, _ in
            Task { await refreshProgressAndPlayTarget() }
        }
        .onChange(of: model.watchHistory) { _, _ in
            Task { await refreshProgressAndPlayTarget() }
        }
        .onAppear {
            isDisappeared = false
        }
        .onChange(of: isTop) { _, nowTop in
            if !nowTop {
                teardownBackdropTrailer()
            } else if !isDisappeared,
                      !anyModalPresented,
                      !backdropTrailerEnded,
                      viewingLimitVerdict == .show,
                      model.settings.trailerAutoplay,
                      !motionReduced {
                if let backdropPlayer {
                    backdropPlayer.play()
                } else if let trailer {
                    startBackdropTrailer(trailer)
                }
            }
        }
        .onChange(of: anyModalPresented) { _, modalOpen in
            if modalOpen {
                backdropPlayer?.pause()
            } else if isTop && !isDisappeared && !backdropTrailerEnded && viewingLimitVerdict == .show && model.settings.trailerAutoplay && !motionReduced {
                backdropPlayer?.play()
            }
        }
        .onDisappear {
            isDisappeared = true
            teardownBackdropTrailer()
        }
    }

    @ViewBuilder
    private var detailScrollView: some View {
        let baseScroll = ScrollView(showsIndicators: false) {
            VStack(alignment: .leading, spacing: 14) {
                    VStack(alignment: .leading, spacing: 6) {
                        if let logoURL = activeCard.logo, !logoURL.isEmpty {
                            PolarTitleLogo(
                                logoURL: logoURL,
                                backdropURL: nil,
                                title: displayedTitle,
                                spot: .detail,
                                maxHeight: 54,
                                alignment: .leading
                            )
                        } else {
                            Text(displayedTitle)
                                .font(.polar(24, weight: .bold))
                                .tracking(-0.4)
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(2)
                        }

                        if let sub = animeSubtitle {
                            Text(sub)
                                .font(.polar(13, weight: .medium))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                        }

                        factsRow

                        if let ratings, model.settings.ratingsEnabled {
                            ratingsStrip(ratings)
                                .padding(.top, 2)
                        }

                        if let airing = airingLine {
                            Text(airing)
                                .font(.polar(13, weight: .semibold).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                                .padding(.top, 2)
                        }
                    }

                    if let metaError, title == nil {
                        PolarErrorState(
                            title: "Couldn't Load Full Details",
                            message: metaError,
                            retryTitle: "Try Again",
                            onRetry: { Task { await loadDetails() } }
                        )
                        .background(PolarColors.fill1, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
                    }

                    primaryButtons

                    if let resume = activeResume, resume.duration > 0 {
                        resumeIndicator(resume)
                    } else if playTarget?.kind == .next, let sub = primarySubtitle {
                        Text(sub)
                            .font(.polar(.subheadline, weight: .bold))
                            .foregroundStyle(PolarColors.ink)
                    }

                    if let tagline = richInfo?.tagline, !tagline.isEmpty {
                        Text(tagline)
                            .font(.polar(14, weight: .medium))
                            .italic()
                            .foregroundStyle(PolarColors.inkSecondary)
                    }

                    if let desc = synopsis, !desc.isEmpty {
                        overviewSection(desc)
                    } else if loadingMeta {
                        VStack(alignment: .leading, spacing: 7) {
                            PolarSkeleton(cornerRadius: 5).frame(height: 12)
                            PolarSkeleton(cornerRadius: 5).frame(height: 12)
                            PolarSkeleton(cornerRadius: 5).frame(height: 12).frame(maxWidth: 220)
                        }
                    }

                    creditsLines

                    if let awards = ratings?.awards, !awards.isEmpty, awards.lowercased() != "n/a" {
                        Label(awards, systemImage: "trophy.fill")
                            .font(.polar(.caption, weight: .medium))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(2)
                    }

                    iconActionBar
                        .padding(.top, 4)

                    if let notice = batchNotice ?? ratingNotice {
                        Text(notice)
                            .font(.polar(.caption, weight: .medium))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }

                    tabsBar
                        .padding(.top, 4)

                    if settled {
                        // The tabs' content swaps in place, sliding in from the chosen tab's side.
                        ZStack(alignment: .topLeading) {
                            tabBody
                                .id(shownTab)
                                .transition(.polarSwap(from: tabEdge, reduced: motionReduced))
                        }
                        .frame(maxWidth: .infinity, alignment: .topLeading)
                        .transition(.opacity.animation(.easeOut(duration: 0.2)))
                    } else {
                        Color.clear.frame(height: 400)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 14)
                .padding(.bottom, 44)
        }
        .scrollDismissesKeyboard(.interactively)

        if #available(iOS 18.0, *), inDrawer {
            baseScroll
                .onScrollGeometryChange(for: Bool.self) { geo in
                    geo.contentOffset.y + geo.contentInsets.top <= 2
                } action: { _, atTop in
                    isScrollAtTop = atTop
                }
                .simultaneousGesture(
                    DragGesture(minimumDistance: 12, coordinateSpace: .global)
                        .onChanged { value in
                            let dx = value.translation.width
                            let dy = value.translation.height
                            if !isDraggingSheet {
                                guard isScrollAtTop, dy > 10, abs(dy) > abs(dx) * 1.35 else { return }
                                isDraggingSheet = true
                            }
                            onDragChanged?(max(0, dy))
                        }
                        .onEnded { value in
                            guard isDraggingSheet else { return }
                            isDraggingSheet = false
                            onDragEnded?(max(0, value.translation.height), value.predictedEndTranslation.height)
                        }
                )
        } else {
            baseScroll
        }
    }

    // MARK: Pinned 16:9 media header, pulled down to close

    private var headerArt: String? {
        activeCard.background ?? anime?.background ?? activeCard.poster ?? anime?.poster
    }

    private func pinnedMediaHeader(height: CGFloat) -> some View {
        ZStack(alignment: .top) {
            sheetBackground
            PolarImage(url: headerArt, maxPixelSize: 1200)
                .frame(maxWidth: .infinity)
                .frame(height: height)
                .clipped()

            if let backdropPlayer, !backdropTrailerEnded {
                BackdropVideoLayer(player: backdropPlayer)
                    .frame(maxWidth: .infinity)
                    .frame(height: height)
                    .clipped()
                    .allowsHitTesting(false)
                    .transition(.opacity.animation(.easeInOut(duration: 0.35)))
            }

            LinearGradient(
                stops: [
                    .init(color: Color.black.opacity(0.42), location: 0.0),
                    .init(color: .clear, location: 0.28),
                    .init(color: .clear, location: 0.72),
                    .init(color: sheetBackground.opacity(0.72), location: 0.90),
                    .init(color: sheetBackground, location: 1.0),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
            .frame(height: height)
            .allowsHitTesting(false)

            // Dedicated drag layer behind navigation buttons so VoiceOver frames on Back/Close stay exact.
            if inDrawer {
                Color.clear
                    .frame(maxWidth: .infinity)
                    .frame(height: height)
                    .contentShape(Rectangle())
                    .accessibilityHidden(true)
                    .gesture(
                        DragGesture(minimumDistance: 8, coordinateSpace: .global)
                            .onChanged { value in
                                let dx = value.translation.width
                                let dy = value.translation.height
                                if !headerDragActive {
                                    guard dy > 6, abs(dy) > abs(dx) * 1.1 else { return }
                                    headerDragActive = true
                                }
                                onDragChanged?(max(0, dy))
                            }
                            .onEnded { value in
                                guard headerDragActive else { return }
                                headerDragActive = false
                                onDragEnded?(max(0, value.translation.height), value.predictedEndTranslation.height)
                            }
                    )

                Capsule()
                    .fill(Color.white.opacity(0.42))
                    .frame(width: 36, height: 4)
                    .padding(.top, 7)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)

                HStack {
                    if let onBack {
                        mediaButton("chevron.left", label: "Back", id: "detail.back", action: onBack)
                    }
                    Spacer()
                    if let onClose {
                        mediaButton("xmark", label: "Close", id: "detail.close", action: onClose)
                    }
                }
                .padding(.horizontal, 8)
                .padding(.top, 8)
                .zIndex(10)
            }

            // Bottom-trailing mute / replay button when inline trailer is active, or trailer play button
            if trailer != nil {
                VStack {
                    Spacer()
                    HStack {
                        Spacer()
                        if backdropPlayer != nil {
                            mediaButton(
                                backdropTrailerEnded ? "arrow.counterclockwise" : (backdropTrailerMuted ? "speaker.slash.fill" : "speaker.wave.2.fill"),
                                label: backdropTrailerEnded ? "Replay trailer" : (backdropTrailerMuted ? "Unmute trailer" : "Mute trailer"),
                                id: "detail.trailerToggle"
                            ) {
                                if backdropTrailerEnded {
                                    backdropTrailerEnded = false
                                    backdropPlayer?.seek(to: .zero)
                                    backdropPlayer?.play()
                                } else {
                                    backdropTrailerMuted.toggle()
                                    backdropPlayer?.isMuted = backdropTrailerMuted
                                }
                            }
                        } else {
                            mediaButton("play.rectangle.fill", label: "Watch trailer", id: "detail.watchTrailer") {
                                showingFullTrailer = true
                            }
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.bottom, 6)
                }
                .frame(height: height)
                .zIndex(10)
            }
        }
        .frame(height: height)
        .clipped()
    }

    private func mediaButton(_ icon: String, label: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.polar(14, weight: .bold))
                .foregroundStyle(.white)
                .frame(width: 34, height: 34)
                .background(Color.black.opacity(0.62), in: Circle())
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

    private var factsRow: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                if model.settings.ratingsEnabled, let score = anime?.score {
                    HStack(spacing: 4) {
                        Image(systemName: "star.fill")
                            .font(.polar(9, weight: .bold))
                            .foregroundStyle(PolarColors.imdbGold)
                        Text(formattedAnimeScore(score))
                            .font(.polar(12, weight: .semibold).monospacedDigit())
                            .foregroundStyle(PolarColors.ink)
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 3)
                    .background(PolarColors.fill2, in: Capsule())
                }

                if let year = activeCard.releaseInfo.flatMap({ $0.firstMatch(of: /\d{4}/).map { String($0.output) } }) {
                    fact(year)
                }

                if let rated = ratings?.rated, !rated.isEmpty {
                    Text(rated)
                        .font(.polar(11, weight: .bold))
                        .foregroundStyle(PolarColors.ink.opacity(0.85))
                        .padding(.horizontal, 5)
                        .padding(.vertical, 2)
                        .overlay(RoundedRectangle(cornerRadius: 3, style: .continuous).strokeBorder(PolarColors.ink.opacity(0.4), lineWidth: 0.8))
                }

                if isSeries, !seasons.isEmpty {
                    let regularSeasons = seasons.filter { $0 > 0 }
                    let eps = title?.episodes.filter { $0.season > 0 }.count ?? 0
                    if isContinuousAnime {
                        fact("\(eps.formatted()) Episode\(eps == 1 ? "" : "s")")
                    } else {
                        fact(regularSeasons.count > 1 ? "\(regularSeasons.count) Seasons" : "\(eps) Episode\(eps == 1 ? "" : "s")")
                    }
                } else if let runtime = runtimeLabel {
                    fact(runtime)
                }

                if let format = anime?.format ?? animeDetails?.format {
                    fact(Self.formatLabel(format))
                }

                if let status = anime?.status ?? animeDetails?.status {
                    fact(Self.statusLabel(status))
                }

                if model.settings.ratingsEnabled, anime == nil, ratings?.imdb == nil, let rating = activeCard.rating, !rating.isEmpty {
                    ImdbRatingBadge(rating: rating)
                }
            }
            .lineLimit(1)
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
    }

    private func fact(_ text: String) -> some View {
        Text(text)
            .font(.polar(.subheadline, weight: .medium))
            .foregroundStyle(PolarColors.inkSecondary)
    }

    static func formatLabel(_ raw: String) -> String {
        switch raw.uppercased() {
        case "TV": return "TV"
        case "TV_SHORT": return "TV Short"
        case "MOVIE": return "Movie"
        case "SPECIAL": return "Special"
        case "OVA": return "OVA"
        case "ONA": return "ONA"
        case "MUSIC": return "Music"
        default: return raw.capitalized
        }
    }

    static func statusLabel(_ raw: String) -> String {
        switch raw.uppercased() {
        case "RELEASING": return "Airing"
        case "FINISHED": return "Finished"
        case "NOT_YET_RELEASED": return "Upcoming"
        case "CANCELLED": return "Cancelled"
        case "HIATUS": return "On Hiatus"
        default: return raw.replacingOccurrences(of: "_", with: " ").capitalized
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
        let span = days > 0 ? "\(days)d \(hours)h" : hours > 0 ? "\(hours)h \(mins)m" : "\(mins)m"
        return "Episode \(ep) in \(span)"
    }

    private func ratingsStrip(_ r: TitleRatings) -> some View {
        RatingPillsRow(ratings: r, settings: model.settings)
    }

    // MARK: Play & Download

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
        if let resume = activeResume, resume.duration > 0 || playTarget?.kind == .next,
           let ep = title?.episodes.first(where: { $0.id == primaryVideoId }), let overview = ep.overview, !overview.isEmpty {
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

    /// `play`: the Play button, which starts the best match by itself when Settings → Sources → Auto-Pick is
    /// on or when resuming (`playTarget.resumeAt > 0`); Download and Sources always list them.
    private func makePrimarySourceRequest(play: Bool = false) -> SourceSheetRequest {
        SourceSheetRequest(
            card: activeCard,
            videoId: primaryVideoId,
            subtitle: primarySubtitle,
            season: playTarget?.season,
            episode: playTarget?.episode,
            episodeTitle: playTarget?.episodeTitle,
            resumeAt: playTarget?.resumeAt ?? 0,
            runtimeSec: estimatedRuntimeSeconds,
            episodes: title?.episodes ?? [],
            isAnime: isAnime,
            autoStart: play && (model.settings.autoPickSource || (playTarget?.resumeAt ?? 0) > 0)
        )
    }

    private var primaryButtons: some View {
        let primaryLabel: String = {
            if isContinuousAnime, let target = playTarget, let s = target.season, s > 0,
               let abs = continuousChunks.absoluteNumbers[primaryVideoId] {
                switch target.kind {
                case .resume: return "Resume Episode \(abs)"
                case .next: return "Next: Episode \(abs)"
                case .start: return "Play Episode \(abs)"
                }
            }
            return playTarget?.label ?? "Play"
        }()
        let currentDownload = model.downloadForVideo(primaryVideoId)
        let completedOffline = currentDownload.flatMap { $0.state == .done ? $0 : nil }
        let dlTargetLabel: String = {
            if let s = playTarget?.season, let e = playTarget?.episode {
                let code = episodeDisplayCode(season: s, episode: e, videoId: primaryVideoId)
                return "Download \(code)"
            }
            return "Download"
        }()

        return VStack(spacing: 8) {
            Button {
                if let completedOffline {
                    offlinePlayback = completedOffline.asPlaybackRequest(resumeAt: playTarget?.resumeAt ?? 0)
                } else {
                    sourceSheetDownloadOnly = false
                    sourceSheet = makePrimarySourceRequest(play: true)
                }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: completedOffline != nil ? "arrow.down.circle.fill" : "play.fill")
                        .font(.polar(18, weight: .bold))
                    Text(completedOffline != nil ? "Play Offline" : primaryLabel)
                        .font(.polar(16, weight: .bold))
                }
                .foregroundStyle(PolarColors.pillInk)
                .frame(maxWidth: .infinity)
                .frame(height: 46)
                .background(PolarColors.pillLight, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .buttonStyle(PosterPressStyle())
            .accessibilityIdentifier("detail.play")

            primaryDownloadButton(currentDownload: currentDownload, defaultLabel: dlTargetLabel)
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
                        Text("Downloading \(Int(dl.progressFraction * 100))%")
                            .font(.polar(16, weight: .semibold).monospacedDigit())
                    }
                    .foregroundStyle(PolarColors.ink)
                    .frame(maxWidth: .infinity)
                    .frame(height: 46)
                    .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                .buttonStyle(PosterPressStyle())

            case .paused:
                Button {
                    model.resumeDownload(id: dl.id)
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "arrow.clockwise.circle.fill")
                            .font(.polar(16, weight: .semibold))
                        Text("Resume Download (\(Int(dl.progressFraction * 100))%)")
                            .font(.polar(16, weight: .semibold).monospacedDigit())
                    }
                    .foregroundStyle(PolarColors.ink)
                    .frame(maxWidth: .infinity)
                    .frame(height: 46)
                    .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                .buttonStyle(PosterPressStyle())

            case .done:
                Menu {
                    Button {
                        offlinePlayback = dl.asPlaybackRequest(resumeAt: playTarget?.resumeAt ?? 0)
                    } label: {
                        Label("Play Offline", systemImage: "play.fill")
                    }
                    Button(role: .destructive) {
                        confirmingPrimaryDownloadDelete = true
                    } label: {
                        Label("Delete Download", systemImage: "trash")
                    }
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.polar(16, weight: .semibold))
                            .foregroundStyle(.green)
                        Text("Downloaded")
                            .font(.polar(16, weight: .semibold))
                    }
                    .foregroundStyle(PolarColors.ink)
                    .frame(maxWidth: .infinity)
                    .frame(height: 46)
                    .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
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
                            .foregroundStyle(.orange)
                        Text("Download Failed · Retry")
                            .font(.polar(16, weight: .semibold))
                    }
                    .foregroundStyle(PolarColors.ink)
                    .frame(maxWidth: .infinity)
                    .frame(height: 46)
                    .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                .buttonStyle(PosterPressStyle())
            }
        } else {
            Button {
                sourceSheetDownloadOnly = true
                sourceSheet = makePrimarySourceRequest()
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "arrow.down.to.line")
                        .font(.polar(16, weight: .semibold))
                    Text(defaultLabel)
                        .font(.polar(16, weight: .semibold))
                }
                .foregroundStyle(PolarColors.ink)
                .frame(maxWidth: .infinity)
                .frame(height: 46)
                .background(PolarColors.fill3, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .buttonStyle(PosterPressStyle())
        }
    }

    private func resumeIndicator(_ resume: Resume) -> some View {
        let remaining = max(0, Int((resume.duration - resume.position) / 60))
        return VStack(alignment: .leading, spacing: 6) {
            if let sub = primarySubtitle {
                Text(sub)
                    .font(.polar(.subheadline, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
            }
            HStack(spacing: 10) {
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule().fill(PolarColors.fill4)
                        Capsule()
                            .fill(accent)
                            .frame(width: geo.size.width * min(max(resume.progressFraction, 0.02), 1.0))
                    }
                }
                .frame(height: 4)

                Text("\(remaining)m left")
                    .font(.polar(.caption, weight: .medium).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
    }

    // MARK: Synopsis & credits

    private func overviewSection(_ text: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(text)
                .font(.polar(14))
                .lineSpacing(3)
                .foregroundStyle(PolarColors.ink.opacity(0.9))
                .lineLimit(expandOverview ? nil : 3)
            if text.count > 140 {
                Button(expandOverview ? "Less" : "… more") {
                    withAnimation(.easeOut(duration: 0.2)) {
                        expandOverview.toggle()
                    }
                }
                .font(.polar(.caption, weight: .semibold))
                .foregroundStyle(PolarColors.inkSecondary)
                .frame(minHeight: 32, alignment: .leading)
                .sensoryFeedback(.impact(weight: .light), trigger: expandOverview)
            }
        }
    }

    @ViewBuilder
    private var creditsLines: some View {
        let cast = title?.cast ?? []
        let crew = title?.director ?? []
        let studios = animeDetails?.studios.isEmpty == false ? animeDetails!.studios : (richInfo?.studios ?? [])
        let genres = anime?.genres.isEmpty == false ? anime!.genres : (title?.genres ?? [])
        let richPeople = richInfo?.people ?? []
        let richCrew = richInfo?.crew ?? []
        if !cast.isEmpty || !crew.isEmpty || !studios.isEmpty || !genres.isEmpty || !richPeople.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                if !studios.isEmpty {
                    creditLine("Studio: \(studios.prefix(3).joined(separator: ", "))")
                }
                if !genres.isEmpty {
                    creditLine("Genres: \(genres.prefix(5).joined(separator: ", "))")
                }
                if !richPeople.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: 10) {
                            ForEach(Array(richPeople.prefix(16).enumerated()), id: \.offset) { _, person in
                                personChip(person)
                            }
                        }
                    }
                    .padding(.vertical, 2)
                } else if !cast.isEmpty {
                    let shown = expandCast ? cast : Array(cast.prefix(3))
                    HStack(alignment: .firstTextBaseline, spacing: 0) {
                        creditLine("Cast: \(shown.joined(separator: ", "))")
                        if !expandCast && cast.count > 3 {
                            Button(" … more") {
                                withAnimation(.easeOut(duration: 0.18)) { expandCast = true }
                            }
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(PolarColors.ink.opacity(0.78))
                            .sensoryFeedback(.impact(weight: .light), trigger: expandCast)
                        }
                    }
                }
                if !richCrew.isEmpty {
                    let role = isSeries ? (richCrew.count > 1 ? "Creators" : "Creator") : (richCrew.count > 1 ? "Directors" : "Director")
                    FlowLayout(spacing: 6) {
                        Text("\(role):")
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkTertiary)
                            .padding(.top, 2)
                        ForEach(Array(richCrew.prefix(3).enumerated()), id: \.offset) { idx, member in
                            if let tmdbId = member.tmdbId {
                                Button {
                                    selectedPersonRef = PersonLookupRef(tmdbId: tmdbId, name: member.name)
                                } label: {
                                    Text(idx < min(richCrew.count, 3) - 1 ? "\(member.name)," : member.name)
                                        .font(.polar(.caption, weight: .semibold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .underline()
                                }
                                .buttonStyle(.plain)
                            } else {
                                Text(idx < min(richCrew.count, 3) - 1 ? "\(member.name)," : member.name)
                                    .font(.polar(.caption))
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                        }
                    }
                } else if !crew.isEmpty {
                    let role = isSeries ? (crew.count > 1 ? "Creators" : "Creator") : (crew.count > 1 ? "Directors" : "Director")
                    creditLine("\(role): \(crew.prefix(3).joined(separator: ", "))")
                }
            }
        }
    }

    private func personChip(_ person: TitlePersonInfo) -> some View {
        let label = VStack(spacing: 4) {
            ZStack {
                Circle().fill(PolarColors.surfaceElevated)
                if let photo = person.photo, !photo.isEmpty {
                    PolarImage(url: photo, maxPixelSize: 160)
                        .clipShape(Circle())
                } else {
                    Text(String(person.name.prefix(1)).uppercased())
                        .font(.polar(16, weight: .bold))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }
            .frame(width: 54, height: 54)
            .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.75))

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
        .frame(width: 72)

        return Group {
            if let tmdbId = person.tmdbId {
                Button {
                    selectedPersonRef = PersonLookupRef(tmdbId: tmdbId, name: person.name)
                } label: {
                    label
                }
                .buttonStyle(PosterPressStyle())
                .accessibilityLabel("\(person.name)\(person.character.map { ", as \($0)" } ?? "")")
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

    // MARK: Actions

    private var iconActionBar: some View {
        let saved = model.isSaved(card.id)
        return HStack(spacing: 0) {
            actionGlyphButton(icon: saved ? "checkmark" : "plus", label: "My List", active: saved) {
                saveHaptic += 1
                model.toggleLibrary(card: activeCard)
            }
            .accessibilityIdentifier("detail.watchlist")
            .sensoryFeedback(.impact(flexibility: .soft), trigger: saveHaptic)

            actionGlyphButton(icon: "text.badge.plus", label: "Playlist") {
                showingPlaylistPicker = true
            }

            if trailer != nil {
                actionGlyphButton(icon: "play.rectangle", label: "Trailer") {
                    showingFullTrailer = true
                }
            } else if !isSeries {
                actionGlyphButton(
                    icon: movieIsWatched ? "checkmark.circle.fill" : "checkmark.circle",
                    label: movieIsWatched ? "Watched" : "Mark Seen",
                    active: movieIsWatched
                ) {
                    toggleMovieWatched()
                }
            }

            actionGlyphButton(icon: "square.stack.3d.up", label: "Sources") {
                sourceSheetDownloadOnly = false
                sourceSheet = makePrimarySourceRequest()
            }

            Menu {
                if !isSeries {
                    Button {
                        toggleMovieWatched()
                    } label: {
                        Label(
                            movieIsWatched ? "Mark as Unwatched" : "Mark as Watched",
                            systemImage: movieIsWatched ? "eye.slash" : "checkmark.circle"
                        )
                    }
                }

                let batch = activeDownloadBatch
                if isSeries && !batch.episodes.isEmpty {
                    Button {
                        Task { await downloadSeason() }
                    } label: {
                        Label(
                            batchDownloading ? "Downloading \(batch.label)…" : "Download \(batch.label)",
                            systemImage: "arrow.down.to.line"
                        )
                    }
                    .disabled(batchDownloading)
                }

                Button {
                    showingRateSheet = true
                } label: {
                    Label("Rate Title", systemImage: "star")
                }

                Button {
                    showingWatchParty = true
                } label: {
                    Label("Watch Party", systemImage: "person.2")
                }

                Divider()

                ShareLink(item: shareItem) {
                    Label("Share", systemImage: "square.and.arrow.up")
                }
            } label: {
                VStack(spacing: 6) {
                    Image(systemName: "ellipsis")
                        .font(.polar(22, weight: .regular))
                        .foregroundStyle(PolarColors.ink)
                        .frame(height: 26)
                    Text("More")
                        .font(.polar(11, weight: .medium))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                }
                .frame(maxWidth: .infinity)
                .frame(minHeight: 48)
                .padding(.vertical, 6)
                .contentShape(Rectangle())
            }
            .accessibilityLabel("More actions")
        }
        .frame(maxWidth: .infinity)
    }

    private func actionGlyphButton(icon: String, label: String, active: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 6) {
                Image(systemName: icon)
                    .font(.polar(22, weight: .regular))
                    .foregroundStyle(PolarColors.ink)
                    .frame(height: 26)
                    .contentTransition(.symbolEffect(.replace))
                    .symbolEffect(.bounce, value: active)
                Text(label)
                    .font(.polar(11, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity)
            .frame(minHeight: 48)
            .padding(.vertical, 6)
            .contentShape(Rectangle())
        }
        .buttonStyle(PosterPressStyle())
    }

    // MARK: Tabs

    private var tabsBar: some View {
        VStack(spacing: 0) {
            Rectangle().fill(PolarColors.hairline).frame(height: 0.5)
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 22) {
                    ForEach(availableTabs) { tab in
                        let isSelected = shownTab == tab
                        Button {
                            guard tab != shownTab else { return }
                            tabEdge = PolarMotion.edge(from: shownTab, to: tab, in: availableTabs)
                            withAnimation(PolarMotion.snappy) {
                                selectedTab = tab
                            }
                        } label: {
                            VStack(spacing: 10) {
                                // The accent line slides from tab to tab.
                                Color.clear
                                    .frame(height: 3)
                                    .overlay {
                                        if isSelected {
                                            Rectangle()
                                                .fill(accent)
                                                .matchedGeometryEffect(id: "underline", in: tabUnderline)
                                        }
                                    }
                                Text(tab.rawValue)
                                    .font(.polar(15, weight: .bold))
                                    .foregroundStyle(isSelected ? PolarColors.ink : PolarColors.inkTertiary)
                            }
                            .frame(minHeight: 44)
                            .fixedSize(horizontal: true, vertical: false)
                        }
                        .buttonStyle(.plain)
                        .sensoryFeedback(.selection, trigger: isSelected) { _, now in now }
                        .accessibilityAddTraits(isSelected ? .isSelected : [])
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var tabBody: some View {
        switch shownTab {
        case .episodes:
            if isSeries {
                if title == nil && loadingMeta {
                    VStack(spacing: 12) {
                        ForEach(0..<3, id: \.self) { _ in
                            PolarSkeleton(cornerRadius: 6).frame(height: 74)
                        }
                    }
                } else {
                    TitleEpisodesSection(
                        card: activeCard,
                        seasons: seasons,
                        selectedSeason: $selectedSeason,
                        episodes: seasonEpisodes,
                        progress: progressByVideo,
                        flags: isContinuousAnime ? (continuousFlags ?? EpisodeFlagSet()) : (flagsBySeason[selectedSeason] ?? EpisodeFlagSet()),
                        flagsBySeason: flagsBySeason,
                        onEnsureSeasonFlags: { neededSeasons in
                            Task {
                                for season in neededSeasons where flagsBySeason[season] == nil {
                                    await loadFlags(for: season)
                                }
                            }
                        },
                        ratings: episodeRatings.mapValues(\.rating),
                        runtime: runtimeLabel,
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
                            Task { await selectEpisodeOrder(groupId) }
                        },
                        isContinuousAnime: isContinuousAnime,
                        useAbsoluteFlags: isContinuousAnime,
                        selectedChunkId: $selectedChunkId
                    )
                }
            }
        case .collection:
            collectionGrid
        case .moreLikeThis:
            moreLikeThisGrid
        case .details:
            AnimeDetailsPanel(anime: anime, details: animeDetails, title: title, showAllTags: animeSpoilerTags)
        case .trailers:
            trailersTabContent
        }
    }

    @ViewBuilder
    private var collectionGrid: some View {
        let cols = Array(repeating: GridItem(.flexible(), spacing: 8), count: 3)
        let items = collectionCards.filter { $0.id != card.id }
        VStack(alignment: .leading, spacing: 10) {
            if let colName = richInfo?.collection?.name, !colName.isEmpty {
                Text(colName)
                    .font(.polar(16, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
            }
            if items.isEmpty && loadingMeta {
                LazyVGrid(columns: cols, spacing: 10) {
                    ForEach(0..<6, id: \.self) { _ in
                        PolarSkeleton(cornerRadius: PolarRadii.card).aspectRatio(2.0 / 3.0, contentMode: .fit)
                    }
                }
            } else if items.isEmpty {
                PolarEmptyState(
                    icon: "square.stack.3d.down.right",
                    title: "No Other Titles in Collection",
                    message: "Additional entries in this collection will appear here when available.",
                    compact: true
                )
            } else {
                LazyVGrid(columns: cols, spacing: 10) {
                    ForEach(items, id: \.id) { item in
                        Button {
                            if inDrawer { drawer?.push(card: item) } else { drawer?.open(card: item) }
                        } label: {
                            PolarImage(url: item.poster ?? item.background, maxPixelSize: 340)
                                .aspectRatio(2.0 / 3.0, contentMode: .fill)
                                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                                )
                        }
                        .buttonStyle(PosterPressStyle())
                        .accessibilityLabel(item.name)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var trailersTabContent: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let trailer {
                Button {
                    showingFullTrailer = true
                } label: {
                    VStack(alignment: .leading, spacing: 8) {
                        ZStack {
                            PolarImage(url: headerArt, maxPixelSize: 800)
                                .aspectRatio(16.0 / 9.0, contentMode: .fill)
                                .clipShape(RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))

                            Circle()
                                .fill(Color.black.opacity(0.55))
                                .frame(width: 52, height: 52)
                                .overlay(
                                    Image(systemName: "play.fill")
                                        .font(.polar(20, weight: .bold))
                                        .foregroundStyle(.white)
                                        .offset(x: 2)
                                )
                                .overlay(Circle().strokeBorder(Color.white.opacity(0.85), lineWidth: 1.5))

                            if !trailer.quality.isEmpty {
                                Text(trailer.quality)
                                    .font(.polar(11, weight: .bold))
                                    .foregroundStyle(.white)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 3)
                                    .background(Color.black.opacity(0.65), in: Capsule())
                                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                                    .padding(10)
                            }
                        }

                        Text(trailer.name.isEmpty ? "Trailer: \(activeCard.name)" : trailer.name)
                            .font(.polar(15, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(2)
                    }
                }
                .buttonStyle(PosterPressStyle())
            } else if let ytId = richInfo?.trailerYtId, !ytId.isEmpty {
                extraVideoCard(
                    name: "Trailer: \(activeCard.name)",
                    kind: "Trailer",
                    ytKey: ytId,
                    fallbackArt: headerArt
                )
            }

            if let extras = richInfo?.extras, !extras.isEmpty {
                ForEach(extras.prefix(12), id: \.key) { extra in
                    extraVideoCard(
                        name: extra.name,
                        kind: extra.kind,
                        ytKey: extra.key,
                        fallbackArt: nil
                    )
                }
            }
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
                    PolarImage(url: fallbackArt ?? "https://i.ytimg.com/vi/\(ytKey)/hqdefault.jpg", maxPixelSize: 640)
                        .aspectRatio(16.0 / 9.0, contentMode: .fill)
                        .clipShape(RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))

                    Circle()
                        .fill(Color.black.opacity(0.55))
                        .frame(width: 48, height: 48)
                        .overlay(
                            Image(systemName: "play.fill")
                                .font(.polar(18, weight: .bold))
                                .foregroundStyle(.white)
                                .offset(x: 2)
                        )
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.85), lineWidth: 1.5))

                    Text(kind)
                        .font(.polar(11, weight: .bold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Color.black.opacity(0.65), in: Capsule())
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                        .padding(10)
                }

                Text(name)
                    .font(.polar(15, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
            }
        }
        .buttonStyle(PosterPressStyle())
    }

    private func makeEpisodeSourceRequest(_ ep: Episode, autoStart: Bool) -> SourceSheetRequest {
        let code = episodeDisplayCode(season: ep.season, episode: ep.episode, videoId: ep.id)
        return SourceSheetRequest(
            card: activeCard,
            videoId: ep.id,
            subtitle: ep.title.isEmpty ? code : "\(code) · \(ep.title)",
            season: ep.season,
            episode: ep.episode,
            episodeTitle: ep.title,
            resumeAt: progressByVideo[ep.id]?.position ?? 0,
            runtimeSec: estimatedRuntimeSeconds,
            episodes: title?.episodes ?? [],
            isAnime: isAnime,
            autoStart: autoStart
        )
    }

    private func openEpisode(_ ep: Episode) {
        guard !activeViewingLimit.isRestricted || viewingLimitVerdict == .show else { return }
        if let offline = model.downloadForVideo(ep.id), offline.state == .done {
            offlinePlayback = offline.asPlaybackRequest(resumeAt: progressByVideo[ep.id]?.position ?? 0)
        } else {
            sourceSheetDownloadOnly = false
            let resuming = (progressByVideo[ep.id]?.position ?? 0) > 30
            sourceSheet = makeEpisodeSourceRequest(ep, autoStart: model.settings.autoPickSource || resuming)
        }
    }

    private func chooseSourceForEpisode(_ ep: Episode) {
        guard !activeViewingLimit.isRestricted || viewingLimitVerdict == .show else { return }
        sourceSheetDownloadOnly = false
        sourceSheet = makeEpisodeSourceRequest(ep, autoStart: false)
    }

    private func downloadEpisode(_ ep: Episode) {
        guard !activeViewingLimit.isRestricted || viewingLimitVerdict == .show else { return }
        sourceSheetDownloadOnly = true
        sourceSheet = makeEpisodeSourceRequest(ep, autoStart: false)
    }

    // MARK: Watched State Actions

    private func toggleMovieWatched() {
        if movieIsWatched {
            model.markUnwatched(videoId: card.id)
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
                streamJson: "{}",
                updatedAt: UInt64(Date().timeIntervalSince1970 * 1000)
            )
            model.markWatched(resume: resume)
        }
        Task { await refreshProgressAndPlayTarget() }
    }

    private func toggleEpisodeWatched(_ ep: Episode, watched: Bool) {
        if watched {
            let dur = estimatedRuntimeSeconds ?? 2700
            let resume = Resume(
                metaId: card.id,
                videoId: ep.id,
                kind: "series",
                name: activeCard.name,
                poster: activeCard.poster,
                background: activeCard.background,
                season: ep.season,
                episode: ep.episode,
                episodeTitle: ep.title,
                position: dur,
                duration: dur,
                streamJson: "{}",
                updatedAt: UInt64(Date().timeIntervalSince1970 * 1000)
            )
            model.markWatched(resume: resume)
        } else {
            model.markUnwatched(videoId: ep.id)
        }
        Task { await refreshProgressAndPlayTarget() }
    }

    private func markSeasonWatched(_ eps: [Episode]) {
        model.markSeasonWatched(episodes: eps, card: activeCard)
        Task { await refreshProgressAndPlayTarget() }
    }

    private func markSeasonUnwatched(_ eps: [Episode]) {
        for ep in eps {
            model.markUnwatched(videoId: ep.id)
        }
        Task { await refreshProgressAndPlayTarget() }
    }

    // MARK: More Like This

    private var moreLikeThisGrid: some View {
        let cols = Array(repeating: GridItem(.flexible(), spacing: 8), count: 3)
        let items = related.filter { $0.id != card.id }
        return Group {
            if items.isEmpty && loadingMeta {
                LazyVGrid(columns: cols, spacing: 10) {
                    ForEach(0..<9, id: \.self) { _ in
                        PolarSkeleton(cornerRadius: PolarRadii.card).aspectRatio(2.0 / 3.0, contentMode: .fit)
                    }
                }
            } else if items.isEmpty {
                PolarEmptyState(
                    icon: "sparkles.tv",
                    title: "Nothing Similar Yet",
                    message: "Recommendations will appear here once catalog metadata is available.",
                    compact: true
                )
            } else {
                LazyVGrid(columns: cols, spacing: 10) {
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
                                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                                )
                        }
                        .buttonStyle(PosterPressStyle())
                        .contextMenu {
                            Button {
                                if inDrawer { drawer?.push(card: item) } else { drawer?.open(card: item) }
                            } label: {
                                Label("Open Title", systemImage: "info.circle")
                            }
                            Button {
                                model.toggleLibrary(card: item)
                            } label: {
                                Label(
                                    model.isSaved(item.id) ? "Remove from My List" : "Add to My List",
                                    systemImage: model.isSaved(item.id) ? "bookmark.slash" : "bookmark"
                                )
                            }
                        }
                        .accessibilityLabel(item.name)
                    }
                }
            }
        }
    }

    // MARK: Loading & Backdrop Trailer

    private func refreshProgressAndPlayTarget() async {
        guard let client = model.client else { return }
        let localProgress = client.progressFor(metaId: card.id)
        progressByVideo = Dictionary(localProgress.map { ($0.videoId, $0) }, uniquingKeysWith: { a, _ in a })
        if activeCard.kind != "series" {
            playTarget = client.playTargetForMovie(metaId: card.id)
        } else if let target = try? await client.playTargetForSeries(metaId: card.id) {
            playTarget = target
        }
    }

    private func loadDetails() async {
        guard let client = model.client else { return }
        loadingMeta = true
        metaError = nil

        let localProgress = client.progressFor(metaId: card.id)
        progressByVideo = Dictionary(localProgress.map { ($0.videoId, $0) }, uniquingKeysWith: { a, _ in a })
        if card.kind != "series" {
            playTarget = client.playTargetForMovie(metaId: card.id)
        }

        async let identityTask = client.animeShowInfo(id: card.id)
        async let relatedTask = try? client.recommend(kind: card.kind, id: card.id)

        var loadedMeta: Title?
        do {
            let rich = try await client.metaRich(kind: card.kind, id: card.id)
            richInfo = rich
            loadedMeta = rich.title
        } catch {
            do {
                loadedMeta = try await client.meta(kind: card.kind, id: card.id)
            } catch {
                if !Task.isCancelled {
                    metaError = error.localizedDescription
                }
            }
        }
        // Await anime identity BEFORE exposing `title` so continuous long-running anime
        // (One Piece, Bleach, etc.) render as 100-episode chunks on frame 1 without flashing seasons.
        let identity = await identityTask
        animeIdentity = identity

        if let loadedMeta, card.kind == "series" {
            let continuous = AnimeContinuousOrder.isContinuousLongAnime(
                episodes: loadedMeta.episodes,
                isAnime: anime != nil || identity.isAnime,
                animeSeasons: identity.seasons
            )
            let chunks = continuous ? AnimeContinuousOrder.chunkGroups(episodes: loadedMeta.episodes) : nil
            if let target = try? await client.playTargetForSeries(metaId: card.id) {
                playTarget = target
                if let chunks {
                    selectedChunkId = chunks.groupOf[target.videoId] ?? chunks.groups.first?.id ?? 1
                } else if target.kind == .start, let hint = anime?.seasonHint, loadedMeta.episodes.contains(where: { $0.season == hint }) {
                    // Not started: an anime opened from its season's card opens on that season.
                    selectedSeason = hint
                } else if let targetSeason = target.season {
                    selectedSeason = targetSeason
                }
            } else if let chunks {
                selectedChunkId = chunks.groups.first?.id ?? 1
            } else if let firstSeason = loadedMeta.episodes.first(where: { $0.season > 0 })?.season ?? loadedMeta.episodes.first?.season {
                selectedSeason = firstSeason
            }
        }

        title = loadedMeta
        loadingMeta = false
        let imdbId = card.id.hasPrefix("tt") ? card.id : identity.imdbId

        let kind = card.kind
        let wantsDetails = anime != nil || identity.isAnime
        let anilistId = anime?.anilistId ?? identity.anilistId
        let malId = anime?.malId ?? identity.malId
        async let ratingsTask = Self.fetchRatings(client, imdbId: imdbId, kind: kind)
        async let episodeRatingsTask = Self.fetchEpisodeRatings(client, imdbId: kind == "series" ? imdbId : nil)
        async let detailsTask = wantsDetails ? Self.fetchAnimeDetails(client, anilistId: anilistId, malId: malId) : nil
        async let trailerTask = Self.fetchTrailer(client, imdbId: imdbId)
        async let collectionTask = Self.fetchCollection(client, collectionId: richInfo?.collection?.id)
        async let episodeOrdersTask = Self.fetchEpisodeOrders(client, imdbId: kind == "series" ? imdbId : nil)

        let loadedRatings = await ratingsTask
        ratings = loadedRatings
        if let rated = loadedRatings?.rated {
            ViewingLimitCertificationResolver.shared.seed(id: activeCard.id, rated: rated)
        }
        let viewing = activeViewingLimit
        let rawRelated = await relatedTask ?? []
        related = await ViewingLimitCertificationResolver.shared.filterCards(rawRelated, limit: viewing, client: client)
        let perEpisode = await episodeRatingsTask
        episodeRatings = Dictionary(perEpisode.map { ("\($0.season):\($0.episode)", $0) }, uniquingKeysWith: { a, _ in a })
        animeDetails = await detailsTask
        let loadedTrailer = await trailerTask
        trailer = loadedTrailer
        let rawCollection = await collectionTask
        collectionCards = await ViewingLimitCertificationResolver.shared.filterCards(rawCollection, limit: viewing, client: client)
        episodeOrderOptions = await episodeOrdersTask

        await evaluateViewingLimit()

        if let loadedTrailer,
           !Task.isCancelled,
           !isDisappeared,
           isTop,
           viewingLimitVerdict == .show,
           model.settings.trailerAutoplay,
           !motionReduced,
           !anyModalPresented {
            startBackdropTrailer(loadedTrailer)
        }
    }

    private var restrictedTopBar: some View {
        HStack {
            if let onBack {
                mediaButton("chevron.left", label: "Back", id: "detail.back", action: onBack)
            }
            Spacer()
            if let onClose {
                mediaButton("xmark", label: "Close", id: "detail.close", action: onClose)
            }
        }
        .padding(.horizontal, 8)
        .padding(.top, 8)
    }

    private var restrictedTitleView: some View {
        VStack(spacing: 0) {
            if inDrawer {
                restrictedTopBar
            }
            Spacer()
            PolarEmptyState(
                icon: "hand.raised.fill",
                title: ViewingLimit.notice,
                message: "This title exceeds the active profile's viewing restrictions.",
                actionTitle: onBack != nil ? "Back" : (onClose != nil ? "Close" : nil),
                actionIcon: onBack != nil ? "chevron.left" : "xmark",
                action: onBack ?? onClose
            )
            .padding(.horizontal, 24)
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(sheetBackground.ignoresSafeArea())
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
        guard !Task.isCancelled else { return }
        viewingLimitVerdict = allowed ? .show : .hide
        if !allowed {
            teardownBackdropTrailer()
            sourceSheet = nil
            offlinePlayback = nil
        }
    }

    private func selectEpisodeOrder(_ groupId: String?) async {
        guard let groupId else {
            activeOrderResult = nil
            return
        }
        guard let client = model.client else { return }
        let imdbId = card.id.hasPrefix("tt") ? card.id : animeIdentity?.imdbId
        guard let imdbId else { return }
        activeOrderResult = try? await client.episodeOrder(imdbId: imdbId, groupId: groupId)
    }

    private func startBackdropTrailer(_ video: TrailerVideo) {
        guard !isDisappeared, isTop else { return }
        guard let url = URL(string: video.url), url.scheme == "https" || url.scheme == "http" else { return }
        teardownBackdropTrailer()
        let item = AVPlayerItem(url: url)
        let player = AVPlayer(playerItem: item)
        backdropTrailerMuted = !model.settings.trailerSound
        player.isMuted = backdropTrailerMuted
        player.actionAtItemEnd = .pause
        backdropTrailerEnded = false
        backdropPlayer = player
        trailerEndObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemDidPlayToEndTime,
            object: item,
            queue: .main
        ) { _ in
            Task { @MainActor in
                backdropTrailerEnded = true
            }
        }
        player.play()
    }

    private func teardownBackdropTrailer() {
        if let observer = trailerEndObserver {
            NotificationCenter.default.removeObserver(observer)
            trailerEndObserver = nil
        }
        backdropPlayer?.pause()
        backdropPlayer = nil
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

    /// Filler and recap marks for `season`, from the MAL entry that season maps to (each season of a show is
    /// its own anime on MAL; continuous long-running anime fetch once using the primary TV entry's MAL ID
    /// and index by absolute episode number).
    private func loadFlags(for season: UInt32) async {
        guard let client = model.client else { return }
        guard let identity = animeIdentity, identity.isAnime || anime != nil else { return }
        let titles = [anime?.titleEnglish, anime?.titleRomaji, activeCard.name].compactMap { $0 }

        if isContinuousAnime {
            guard continuousFlags == nil else { return }
            guard let malId = AnimeContinuousOrder.primaryTvMalId(
                animeSeasons: identity.seasons,
                fallback: anime?.malId ?? identity.malId
            ) else { return }
            let flags = await client.animeEpisodeFlags(malId: malId, titles: titles)
            continuousFlags = EpisodeFlagSet(filler: Set(flags.filler), recap: Set(flags.recap))
            return
        }

        guard flagsBySeason[season] == nil else { return }
        let mapping = identity.seasons.first { ($0.tmdbSeason ?? $0.season) == season }
            ?? identity.seasons.first { $0.season == season }
        let fallback = (identity.seasons.count <= 1 || season <= 1) ? (anime?.malId ?? identity.malId) : nil
        guard let malId = mapping?.malId ?? fallback else { return }
        let flags = await client.animeEpisodeFlags(malId: malId, titles: titles)
        let offset = mapping?.episodeOffset ?? 0
        if offset > 0 {
            let shiftedFiller = Set(flags.filler.map { $0 + offset })
            let shiftedRecap = Set(flags.recap.map { $0 + offset })
            flagsBySeason[season] = EpisodeFlagSet(filler: shiftedFiller, recap: shiftedRecap)
        } else {
            flagsBySeason[season] = EpisodeFlagSet(filler: Set(flags.filler), recap: Set(flags.recap))
        }
    }

    private func downloadSeason() async {
        guard !activeViewingLimit.isRestricted || viewingLimitVerdict == .show else { return }
        guard let client = model.client else { return }
        let batch = activeDownloadBatch
        batchDownloading = true
        batchNotice = nil
        var queued = 0
        for ep in batch.episodes {
            if model.downloadForVideo(ep.id) != nil { continue }
            if EpisodeState(ep, progress: nil).unreleased { continue }
            let sources = await client.sourcesFor(
                kind: "series",
                videoId: ep.id,
                device: model.currentDeviceCapabilities(),
                runtimeSec: estimatedRuntimeSeconds,
                connectionMbps: nil,
                isAnime: isAnime
            )
            if let best = sources.sources.first(where: { !$0.source.otherEpisode })?.source {
                let code = episodeDisplayCode(season: ep.season, episode: ep.episode, videoId: ep.id)
                let req = SourceSheetRequest(
                    card: activeCard,
                    videoId: ep.id,
                    subtitle: ep.title.isEmpty ? code : "\(code) · \(ep.title)",
                    season: ep.season,
                    episode: ep.episode,
                    episodeTitle: ep.title,
                    runtimeSec: estimatedRuntimeSeconds
                )
                if (try? model.startDownload(source: best, request: req)) != nil {
                    queued += 1
                }
            }
        }
        batchNotice = queued > 0
            ? "Queued \(queued) episode\(queued == 1 ? "" : "s") for offline download."
            : "No downloadable sources found for the remaining episodes."
        batchDownloading = false
    }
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
            uiView.playerLayer.player = player
        }
    }
}

/// Full-screen native trailer player modal backed by `AVPlayer` + `VideoPlayer`.
private struct TrailerPlayerSheet: View {
    let title: String
    let trailer: TrailerVideo
    @Environment(\.dismiss) private var dismiss
    @State private var player: AVPlayer?

    var body: some View {
        ZStack(alignment: .topLeading) {
            Color.black.ignoresSafeArea()
            if let player {
                VideoPlayer(player: player)
                    .ignoresSafeArea()
            } else {
                ProgressView()
                    .tint(.white)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }

            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(trailer.name.isEmpty ? "Trailer" : trailer.name)
                        .font(.polar(.headline, weight: .bold))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                    Text(title)
                        .font(.polar(.caption))
                        .foregroundStyle(.white.opacity(0.65))
                        .lineLimit(1)
                }
                Spacer()
                Button {
                    dismiss()
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(15, weight: .bold))
                        .foregroundStyle(.white)
                        .frame(width: 36, height: 36)
                        .background(Color.black.opacity(0.65), in: Circle())
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Close trailer")
            }
            .padding(.horizontal, 16)
            .padding(.top, 12)
        }
        .preferredColorScheme(.dark)
        .onAppear {
            guard let url = URL(string: trailer.url) else { return }
            let p = AVPlayer(url: url)
            player = p
            p.play()
        }
        .onDisappear {
            player?.pause()
            player = nil
        }
    }
}

/// Compact 1–10 star rating sheet wired to `PolarClient.trackersRate`.
private struct TitleRateSheet: View {
    let titleName: String
    let kind: String
    let metaId: String
    @Bindable var model: AppModel
    let onRated: (String) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var selectedScore: Int = 8
    @State private var submitting = false

    private var linkedTrackers: [TrackerStatusInfo] {
        model.trackers.filter(\.linked)
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 20) {
                Text(titleName)
                    .font(.polar(.headline, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
                    .multilineTextAlignment(.center)
                    .padding(.top, 8)

                Text("\(selectedScore) / 10")
                    .font(.polar(36, weight: .heavy).monospacedDigit())
                    .foregroundStyle(PolarColors.ink)

                HStack(spacing: 4) {
                    ForEach(1...10, id: \.self) { score in
                        Button {
                            selectedScore = score
                        } label: {
                            Image(systemName: score <= selectedScore ? "star.fill" : "star")
                                .font(.system(size: 22))
                                .foregroundStyle(score <= selectedScore ? PolarColors.imdbGold : PolarColors.inkTertiary)
                                .frame(width: 30, height: 44)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("\(score) out of 10")
                    }
                }
                .sensoryFeedback(.selection, trigger: selectedScore)

                if linkedTrackers.isEmpty {
                    Text("Link Trakt, AniList, MAL, or Simkl in Settings → Trackers to sync ratings.")
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 24)
                } else {
                    Text("Syncs to \(linkedTrackers.map(\.displayName).joined(separator: ", ")).")
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                }

                Button {
                    Task { await submit() }
                } label: {
                    HStack(spacing: 8) {
                        if submitting { ProgressView().controlSize(.small) }
                        Text(submitting ? "Submitting…" : "Submit Rating")
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(PolarPrimaryPillButtonStyle())
                .disabled(submitting || linkedTrackers.isEmpty)
                .padding(.horizontal, 24)

                Spacer()
            }
            .padding(.top, 12)
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle("Rate Title")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents([.height(340)])
    }

    private func submit() async {
        guard let client = model.client else { return }
        submitting = true
        let synced = await client.trackersRate(kind: kind, metaId: metaId, score10: UInt8(selectedScore))
        submitting = false
        onRated(synced > 0 ? "Rated \(selectedScore)/10 across \(synced) tracker\(synced == 1 ? "" : "s")." : "Couldn't submit rating to linked trackers.")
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
    }

    enum KindFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case movie = "Movies"
        case series = "Series"
        var id: String { rawValue }
    }

    let tmdbId: UInt64
    let fallbackName: String
    @Bindable var model: AppModel
    let onSelectCard: (Card) -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.motionReduced) private var reduceMotion
    @State private var info: PersonPageInfo?
    @State private var loading = true
    @State private var errorMessage: String?
    @State private var expandBio = false
    @State private var department: DepartmentFilter = .all
    @State private var kindFilter: KindFilter = .all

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
        NavigationStack {
            ScrollView(showsIndicators: false) {
                VStack(alignment: .leading, spacing: 18) {
                    if loading && info == nil {
                        HStack(spacing: 14) {
                            PolarSkeleton(cornerRadius: 42).frame(width: 84, height: 84)
                            VStack(alignment: .leading, spacing: 8) {
                                PolarSkeleton(cornerRadius: 6).frame(width: 180, height: 18)
                                PolarSkeleton(cornerRadius: 5).frame(width: 120, height: 12)
                            }
                        }
                        PolarSkeleton(cornerRadius: 8).frame(height: 70)
                    } else if let errorMessage, info == nil {
                        PolarErrorState(
                            title: "Couldn't Load Person",
                            message: errorMessage,
                            onRetry: { Task { await load() } }
                        )
                    } else if let info {
                        let roles = roleMap(for: info)
                        let depts = availableDepartments(for: info)

                        HStack(alignment: .top, spacing: 14) {
                            PolarImage(url: info.photo, maxPixelSize: 280)
                                .frame(width: 84, height: 84)
                                .clipShape(Circle())
                                .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 1))

                            VStack(alignment: .leading, spacing: 4) {
                                Text(info.name)
                                    .font(.polar(22, weight: .bold))
                                    .foregroundStyle(PolarColors.ink)
                                if let dept = info.knownFor, !dept.isEmpty {
                                    Text(dept)
                                        .font(.polar(.subheadline, weight: .semibold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                                let dates: String? = {
                                    switch (info.born?.isEmpty == false ? info.born : nil, info.died?.isEmpty == false ? info.died : nil) {
                                    case let (b?, d?): return "\(b) – \(d)"
                                    case let (b?, nil): return "Born \(b)"
                                    case let (nil, d?): return "Died \(d)"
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
                            VStack(alignment: .leading, spacing: 4) {
                                Text(bio)
                                    .font(.polar(14))
                                    .lineSpacing(3)
                                    .foregroundStyle(PolarColors.ink.opacity(0.9))
                                    .lineLimit(expandBio ? nil : 4)
                                if bio.count > 180 {
                                    Button(expandBio ? "Less" : "… more") {
                                        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) { expandBio.toggle() }
                                    }
                                    .font(.polar(.caption, weight: .semibold))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .frame(minHeight: 36, alignment: .leading)
                                }
                            }
                        }

                        if depts.count > 2 || !(info.acting.isEmpty && info.directing.isEmpty && info.writing.isEmpty) {
                            ScrollView(.horizontal, showsIndicators: false) {
                                HStack(spacing: 8) {
                                    if depts.count > 2 {
                                        ForEach(depts) { dept in
                                            personFilterPill(dept.rawValue, selected: department == dept) {
                                                withAnimation(reduceMotion ? nil : PolarMotion.snappy) { department = dept }
                                            }
                                        }
                                        Rectangle().fill(PolarColors.hairline).frame(width: 1, height: 20).padding(.horizontal, 2)
                                    }
                                    ForEach(KindFilter.allCases) { kind in
                                        personFilterPill(kind.rawValue, selected: kindFilter == kind) {
                                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) { kindFilter = kind }
                                        }
                                    }
                                }
                            }
                        }

                        let acting = (department == .all || department == .acting) ? filtered(info.acting) : []
                        let directing = (department == .all || department == .directing) ? filtered(info.directing) : []
                        let writing = (department == .all || department == .writing) ? filtered(info.writing) : []

                        if acting.isEmpty && directing.isEmpty && writing.isEmpty {
                            PolarEmptyState(
                                icon: "film",
                                title: "No Matching Credits",
                                message: "Try clearing the department or type filter to see all credits.",
                                compact: true,
                                actionTitle: "Show All"
                            ) {
                                department = .all
                                kindFilter = .all
                            }
                        } else {
                            if !acting.isEmpty {
                                filmographySection("Acting", listKey: "acting", cards: acting, roles: roles)
                            }
                            if !directing.isEmpty {
                                filmographySection("Directing", listKey: "directing", cards: directing, roles: roles)
                            }
                            if !writing.isEmpty {
                                filmographySection("Writing", listKey: "writing", cards: writing, roles: roles)
                            }
                        }
                    }
                }
                .padding(16)
            }
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle(info?.name ?? fallbackName)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
        .task(id: tmdbId) {
            await load()
        }
    }

    private func personFilterPill(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.polar(13, weight: .semibold))
                .foregroundStyle(selected ? PolarColors.pillInk : PolarColors.ink)
                .padding(.horizontal, 12)
                .frame(minHeight: 36)
                .background(selected ? PolarColors.pillLight : PolarColors.fill2, in: Capsule())
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func filmographySection(_ heading: String, listKey: String, cards: [Card], roles: [String: PersonRoleInfo]) -> some View {
        let cols = Array(repeating: GridItem(.flexible(), spacing: 8), count: 3)
        return VStack(alignment: .leading, spacing: 10) {
            Text("\(heading) (\(cards.count))")
                .font(.polar(16, weight: .bold))
                .foregroundStyle(PolarColors.ink)
            LazyVGrid(columns: cols, spacing: 10) {
                ForEach(cards.prefix(30), id: \.id) { item in
                    let role = roles["\(listKey)|\(item.id)"] ?? roles[item.id]
                    let roleSubtitle: String? = {
                        var parts: [String] = []
                        if let name = role?.name, !name.isEmpty { parts.append(name) }
                        if let eps = role?.episodes, eps > 0 { parts.append("\(eps) ep\(eps == 1 ? "" : "s")") }
                        return parts.isEmpty ? nil : parts.joined(separator: " · ")
                    }()
                    Button {
                        onSelectCard(item)
                    } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            PolarImage(url: item.poster ?? item.background, maxPixelSize: 300)
                                .aspectRatio(2.0 / 3.0, contentMode: .fill)
                                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(PolarColors.hairline, lineWidth: 0.5))
                            Text(item.name)
                                .font(.polar(11, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                            if let roleSubtitle {
                                Text(roleSubtitle)
                                    .font(.polar(10))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .lineLimit(1)
                            }
                        }
                    }
                    .buttonStyle(PosterPressStyle())
                    .contextMenu {
                        Button {
                            onSelectCard(item)
                        } label: {
                            Label("Open Title", systemImage: "info.circle")
                        }
                        Button {
                            model.toggleLibrary(card: item)
                        } label: {
                            Label(
                                model.isSaved(item.id) ? "Remove from My List" : "Add to My List",
                                systemImage: model.isSaved(item.id) ? "bookmark.slash" : "bookmark"
                            )
                        }
                    }
                }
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

/// An anime's Details tab (`AnimeTitle.tsx`: AnimeCharacters + AnimeDetails): characters and their voices,
/// then the facts AniList keeps and its tags.
struct AnimeDetailsPanel: View {
    let anime: AnimeCard?
    let details: AnimeDetailsInfo?
    let title: Title?
    var showAllTags: Bool = false
    @State private var revealTags = false

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            if let chars = details?.characters, !chars.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Characters & Voice Actors")
                        .font(.polar(17, weight: .bold))
                        .foregroundStyle(PolarColors.ink)
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: 12) {
                            ForEach(chars.prefix(24), id: \.id) { ch in
                                VStack(alignment: .leading, spacing: 5) {
                                    ZStack(alignment: .bottomTrailing) {
                                        PolarImage(url: ch.image, maxPixelSize: 280)
                                            .frame(width: 92, height: 124)
                                            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                                        if let va = ch.voiceJaImage ?? ch.voiceEnImage {
                                            PolarImage(url: va, maxPixelSize: 120)
                                                .frame(width: 34, height: 34)
                                                .clipShape(Circle())
                                                .overlay(Circle().strokeBorder(PolarColors.surface, lineWidth: 2))
                                                .offset(x: 6, y: 6)
                                        }
                                    }
                                    Text(ch.name)
                                        .font(.polar(12, weight: .semibold))
                                        .foregroundStyle(PolarColors.ink)
                                        .lineLimit(1)
                                        .padding(.top, 4)
                                    if let va = ch.voiceJaName ?? ch.voiceEnName {
                                        Text(va)
                                            .font(.polar(11))
                                            .foregroundStyle(PolarColors.inkSecondary)
                                            .lineLimit(1)
                                    }
                                    Text(ch.role.capitalized)
                                        .font(.polar(10, weight: .semibold))
                                        .foregroundStyle(PolarColors.inkTertiary)
                                }
                                .frame(width: 92, alignment: .leading)
                            }
                        }
                    }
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
                                .font(.polar(14, weight: .semibold))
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
                let shownTags = showingAll ? Array(tags.prefix(20)) : Array(tags.prefix(8))
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Text("Tags")
                            .font(.polar(17, weight: .bold))
                            .foregroundStyle(PolarColors.ink)
                        Spacer()
                        if !showingAll && tags.count > 8 {
                            Button("Show all (\(tags.count))") {
                                revealTags = true
                            }
                            .font(.polar(12, weight: .semibold))
                            .foregroundStyle(PolarColors.inkSecondary)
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

            if details == nil && anime == nil {
                Text("No details known yet.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
        }
    }

    private var factRows: [(String, String)] {
        var rows: [(String, String)] = []
        if let f = details?.format ?? anime?.format { rows.append(("Format", TitleDetailView.formatLabel(f))) }
        if let e = details?.episodes ?? anime?.episodes { rows.append(("Episodes", "\(e)")) }
        if let d = details?.duration ?? anime?.duration { rows.append(("Episode Length", "\(d) min")) }
        if let s = details?.status ?? anime?.status { rows.append(("Status", TitleDetailView.statusLabel(s))) }
        if let season = details?.season, let year = details?.seasonYear {
            rows.append(("Season", "\(season.capitalized) \(year)"))
        } else if let year = details?.seasonYear ?? anime?.year {
            rows.append(("Year", "\(year)"))
        }
        if let src = details?.source { rows.append(("Source", src.replacingOccurrences(of: "_", with: " ").capitalized)) }
        if let studios = details?.studios, !studios.isEmpty { rows.append(("Studios", studios.prefix(3).joined(separator: ", "))) }
        if let score = details?.averageScore { rows.append(("AniList Score", "\(score)%")) }
        if let fav = details?.favourites { rows.append(("Favourites", fav.formatted())) }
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
