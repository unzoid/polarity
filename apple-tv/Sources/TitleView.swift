import AVKit
import Foundation
import PolarKit
import SwiftUI

/// Threshold at which a video counts as watched (matches `PolarWatched.threshold` default).
private let watchedThreshold = 0.92

private struct DirectPlaybackTarget: Identifiable {
    let id = UUID()
    let playing: Playing
    let source: Source
}

private struct TrailerPlaybackTarget: Identifiable {
    let id = UUID()
    let name: String
    let url: URL
}

private struct TrailerExtraItem: Identifiable, Hashable {
    let id: String
    let name: String
    let kind: String
    let playableURL: URL
    let thumbnailURL: String?
    let detailText: String?
}

private struct TitlePersonTarget: Identifiable, Hashable {
    let id: String
    let name: String
    let character: String?
    let photo: String?
    let personID: UInt64?
}

private struct TitleOptionsMenuState: Identifiable {
    let id = UUID()
    let title: String
    let subtitle: String?
    let anchorRect: CGRect?
    let actions: [TVMenuAction]
}

private enum TitlePanel: Equatable {
    case episodes
    case sources(Playing, subtitle: String)
    case details
    case similar
    case extras
    case ratings
    case playlists
    case playlistName(playlistID: String?)
    case person(TitlePersonTarget)
    case text(heading: String, subtitle: String?, body: String)
}

private struct EpisodeDisplayGroup: Identifiable {
    let id: String
    let label: String
    let episodes: [Episode]
    let displayNumbers: [String: Int]
}

/// Full-screen 10-foot cinema Title Detail page (§5.1–§5.6):
/// - Pure black canvas with subtle top wash (`0.12`), right-anchored `1382×1080` masked backdrop
///   painted immediately from cache, and desktop-matched radial + linear vignette.
/// - Left editorial column (`x = 68`, width `720`, vertically centered):
///   `PolarTitleLogo`, deduplicated `TVFactsLine` (`Genre · Year · Seasons/Runtime · Age · ★ Rating`),
///   4-line synopsis, credits, and vertical borderless `TVActionPill` stack (Play/Resume default-focused).
/// - All secondary surfaces (Episodes, Sources, Details, Person, More Like This, Trailers & Extras,
///   Episode Ratings, Playlists, New/Rename Playlist, Text) open as full-screen `TVPanelStack` layers.
struct TitleView: View {
    private enum ActionSlot: Hashable {
        case play
        case episodes
        case chooseSource
        case library
        case details
        case moreOptions
    }

    let card: Card

    @EnvironmentObject private var library: Library
    @EnvironmentObject private var router: TVRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var richInfo: TitleRichInfo?
    @State private var title: Title?
    @State private var ratings: TitleRatings?
    @State private var episodeRatings: [EpisodeRatingInfo] = []
    @State private var episodeOrders: [EpisodeOrderOption] = []
    @State private var selectedOrderID: String?
    @State private var loadedOrderResult: EpisodeOrderResult?
    @State private var trailerVideo: TrailerVideo?
    @State private var similarCards: [Card] = []
    @State private var collectionCards: [Card] = []
    @State private var problem: String?
    @State private var progress: [String: Resume] = [:]
    @State private var localTint: ArtTint?

    @State private var prefetchedSources: [String: ScoredSourcesResponse] = [:]
    @State private var directPlayTarget: DirectPlaybackTarget?
    @State private var activeTrailer: TrailerPlaybackTarget?
    @State private var launchingVideoID: String?

    @State private var panelStack = TVPanelStackState<TitlePanel>()
    @State private var optionsMenu: TitleOptionsMenuState?
    @State private var moreButtonFrame: CGRect?
    @State private var editorialRevealed = false
    @State private var lastFocusedAction: ActionSlot = .play

    @FocusState private var focusedAction: ActionSlot?
    @Namespace private var actionScope

    private var cachedInfo: TVEnrichedCardInfo? {
        library.cachedInfo(for: card)
    }

    private var shownCard: Card {
        let base = title?.card ?? library.resolvedCard(for: card)
        return Card(
            id: base.id,
            kind: base.kind,
            name: base.name.isEmpty ? card.name : base.name,
            poster: base.poster ?? card.poster,
            background: base.background ?? card.background,
            logo: base.logo ?? card.logo,
            releaseInfo: base.releaseInfo ?? card.releaseInfo,
            rating: base.rating ?? card.rating
        )
    }

    private var isSeries: Bool {
        shownCard.kind == "series"
    }

    private var resolvedCertification: String? {
        let raw = ratings?.rated ?? cachedInfo?.certification
        let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return trimmed.isEmpty ? nil : trimmed
    }

    private var resolvedRatingText: String? {
        guard library.settings.ratingsEnabled else { return nil }
        let raw: String? = ratings?.imdb.map { String(format: "%.1f", $0) }
            ?? cachedInfo?.resolvedRating
            ?? shownCard.rating
        guard let raw else { return nil }
        let cleaned = raw
            .replacingOccurrences(of: "★", with: "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return cleaned.isEmpty ? nil : "★ \(cleaned)"
    }

    /// Deduplicated facts in `Genre · Year · Seasons/Runtime · Age · ★ Rating` order
    /// (`TVFactsLine` inserts `resolvedCertification` immediately before `★ Rating`).
    private var detailFactsParts: [String] {
        var parts: [String] = []

        let genres = (title?.genres.isEmpty == false ? title?.genres : cachedInfo?.genres) ?? []
        if let primaryGenre = genres.first {
            let label = PolarCatalogL10n.genreLabel(primaryGenre).trimmingCharacters(in: .whitespacesAndNewlines)
            if !label.isEmpty {
                parts.append(label)
            }
        }

        if let rawYear = shownCard.releaseInfo?.trimmingCharacters(in: .whitespacesAndNewlines),
           !rawYear.isEmpty {
            let cleanYear = rawYear.trimmingCharacters(in: CharacterSet(charactersIn: "–- "))
            if !cleanYear.isEmpty {
                parts.append(cleanYear)
            }
        }

        var appendedSeasons = false
        if let title, !title.episodes.isEmpty {
            let regularSeasons = Set(title.episodes.map(\.season).filter { $0 > 0 }).count
            if regularSeasons > 0 {
                parts.append(L10n.Media.seasons(count: regularSeasons))
                appendedSeasons = true
            }
        } else if let seasonCount = cachedInfo?.seasonCount, seasonCount > 0 {
            parts.append(L10n.Media.seasons(count: seasonCount))
            appendedSeasons = true
        }

        if !appendedSeasons,
           let runtime = (title?.runtime ?? cachedInfo?.runtime)?.trimmingCharacters(in: .whitespacesAndNewlines),
           !runtime.isEmpty {
            parts.append(runtime)
        }

        if let starRating = resolvedRatingText {
            parts.append(starRating)
        }

        return parts
    }

    private var primaryTarget: (
        playing: Playing,
        label: String,
        systemImage: String,
        subtitle: String,
        episode: Episode?,
        resume: Resume?
    ) {
        let resolved = shownCard
        if let title, !title.episodes.isEmpty,
           let target = upNextTarget(in: title, progress: progress) {
            let ep = target.episode
            let epResume = progress[ep.id]
            let isResuming = target.playing.resumeAt > 0
            return (
                playing: target.playing,
                label: target.label,
                systemImage: isResuming ? "arrow.counterclockwise" : "play.fill",
                subtitle: Self.episodeSubtitle(for: ep, titleName: resolved.name),
                episode: ep,
                resume: epResume
            )
        }

        let existingResume = progress[resolved.id] ?? library.latestResume(for: resolved.id)
        let presentation = PlayTargetLabel.presentation(
            for: resolved,
            resume: existingResume,
            watchedThreshold: library.watchedThresholdFraction
        )
        let playing: Playing
        let targetEpisode: Episode?
        let subtitle: String
        if let existingResume, resolved.kind == "series",
           let s = existingResume.season, let e = existingResume.episode {
            let ep = Episode(
                id: existingResume.videoId,
                season: s,
                episode: e,
                title: existingResume.episodeTitle ?? "",
                overview: nil,
                thumbnail: nil,
                released: nil
            )
            targetEpisode = ep
            playing = Playing(
                card: resolved,
                videoId: existingResume.videoId,
                episode: ep,
                resumeAt: resumeAt(existingResume)
            )
            subtitle = Self.episodeSubtitle(for: ep, titleName: resolved.name)
        } else {
            targetEpisode = nil
            playing = Playing(
                card: resolved,
                videoId: resolved.id,
                episode: nil,
                resumeAt: resumeAt(existingResume)
            )
            subtitle = resolved.name
        }

        return (
            playing: playing,
            label: presentation.title,
            systemImage: presentation.systemImage,
            subtitle: subtitle,
            episode: targetEpisode,
            resume: existingResume
        )
    }

    private var castPeople: [TitlePersonTarget] {
        if let people = richInfo?.people, !people.isEmpty {
            return people.prefix(24).enumerated().map { idx, person in
                TitlePersonTarget(
                    id: "\(person.tmdbId.map(String.init) ?? person.name)#\(idx)",
                    name: person.name,
                    character: person.character,
                    photo: person.photo,
                    personID: person.tmdbId
                )
            }
        }
        if let names = title?.cast, !names.isEmpty {
            return names.prefix(16).enumerated().map { idx, name in
                TitlePersonTarget(
                    id: "\(name)#\(idx)",
                    name: name,
                    character: nil,
                    photo: nil,
                    personID: nil
                )
            }
        }
        return []
    }

    private var trailerExtraItems: [TrailerExtraItem] {
        var items: [TrailerExtraItem] = []
        var seenURLs: Set<String> = []
        let art = shownCard.background ?? shownCard.poster

        if let trailerVideo,
           let url = URL(string: trailerVideo.url),
           !trailerVideo.url.isEmpty,
           seenURLs.insert(trailerVideo.url).inserted {
            let displayName = trailerVideo.name.trimmingCharacters(in: .whitespacesAndNewlines)
            let titleText = displayName.isEmpty
                ? L10n.Detail.trailerFor(title: shownCard.name)
                : displayName
            let qualityText = trailerVideo.quality.trimmingCharacters(in: .whitespacesAndNewlines)
            items.append(
                TrailerExtraItem(
                    id: "trailer:\(trailerVideo.url)",
                    name: titleText,
                    kind: L10n.Detail.trailer,
                    playableURL: url,
                    thumbnailURL: art,
                    detailText: qualityText.isEmpty ? nil : qualityText
                )
            )
        }

        if let extras = richInfo?.extras {
            for extra in extras {
                let rawKey = extra.key.trimmingCharacters(in: .whitespacesAndNewlines)
                guard (rawKey.hasPrefix("http://") || rawKey.hasPrefix("https://")),
                      let url = URL(string: rawKey),
                      seenURLs.insert(rawKey).inserted else {
                    continue
                }
                items.append(
                    TrailerExtraItem(
                        id: "extra:\(rawKey)",
                        name: extra.name.isEmpty ? L10n.Detail.extraKindVideo : extra.name,
                        kind: Self.extraKindLabel(extra.kind),
                        playableURL: url,
                        thumbnailURL: art,
                        detailText: nil
                    )
                )
            }
        }

        return items
    }

    private var isInAnyPlaylist: Bool {
        library.playlists.contains { playlist in
            playlist.items.contains { $0.id == shownCard.id }
        }
    }

    private var prefetchTaskKey: String {
        let target = primaryTarget.playing
        return "\(target.card.kind)|\(target.videoId)|\(title != nil)"
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            baseTitleLayer
                .tvPanelBackdrop(isPresented: panelStack.isPresented, reduceMotion: reduceMotion)
                .focusDisabled(panelStack.isPresented || optionsMenu != nil)

            if panelStack.isPresented {
                TVPanelStack(
                    state: $panelStack,
                    onEmpty: {
                        restoreBaseActionFocus()
                    }
                ) { panel, actions in
                    panelView(for: panel, actions: actions)
                }
                .focusDisabled(optionsMenu != nil)
                .zIndex(20)
            }

            if let menu = optionsMenu {
                TVOptionsMenu(
                    title: menu.title,
                    subtitle: menu.subtitle,
                    actions: menu.actions,
                    anchorRect: menu.anchorRect,
                    onDismiss: {
                        dismissOptionsMenu()
                    }
                )
                .transition(TVOptionsMenu.transition(reduceMotion: reduceMotion))
                .zIndex(30)
            }
        }
        .coordinateSpace(name: "tv-title-canvas")
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .ignoresSafeArea()
        .toolbar(.hidden, for: .navigationBar)
        .task(id: card.id) {
            if focusedAction == nil {
                focusedAction = .play
            }
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(60))
                if focusedAction == nil && !panelStack.isPresented && optionsMenu == nil {
                    focusedAction = .play
                }
            }
            await load(force: false)
        }
        .task(id: prefetchTaskKey) {
            await prefetchPrimarySources()
        }
        .onExitCommand {
            if optionsMenu != nil {
                dismissOptionsMenu()
            } else if panelStack.isPresented {
                let wasLast = panelStack.entries.count == 1
                if reduceMotion {
                    _ = panelStack.pop()
                } else {
                    withAnimation(TVTheme.panelOut) {
                        _ = panelStack.pop()
                    }
                }
                if wasLast {
                    restoreBaseActionFocus()
                }
            } else {
                router.closeDetail()
            }
        }
        .onAppear {
            reloadProgress()
            library.updateAmbientTint(for: shownCard, immediate: true)
            if focusedAction == nil {
                focusedAction = .play
            }
            if reduceMotion {
                editorialRevealed = true
            } else {
                withAnimation(TVTheme.reveal.delay(0.08)) {
                    editorialRevealed = true
                }
            }
        }
        .onChange(of: focusedAction) { _, next in
            if let next {
                lastFocusedAction = next
            }
        }
        .fullScreenCover(
            item: $directPlayTarget,
            onDismiss: {
                reloadProgress()
                library.refreshProgress()
            }
        ) { target in
            PlayerScreen(playing: target.playing, source: target.source)
        }
        .fullScreenCover(item: $activeTrailer) { trailer in
            TVTrailerPlayerView(title: trailer.name, url: trailer.url)
        }
    }

    // MARK: - Base Title Page (§5.2 & §5.3)

    private var baseTitleLayer: some View {
        let shown = shownCard
        let target = primaryTarget

        return ZStack(alignment: .topLeading) {
            // 1. Canvas (#000000) + calm top wash (0.12)
            TVAmbientBackground(tint: localTint ?? library.ambientTint, washOpacity: 0.12)

            // 2. Right-anchored 1382×1080 masked backdrop (instant cached first frame)
            titleBackdrop(for: shown)

            // 3. Full-screen §5.2 elliptical + linear vignette
            titleVignette

            // 4. Left editorial column (x = 68, width 720, vertically centered)
            // Keep alpha >= 0.01 before reveal so tvOS UIFocusSystem accepts initial default focus on frame 0.
            editorialColumn(for: shown, target: target)
                .padding(.leading, TVTheme.inset)
                .padding(.top, 104)
                .padding(.bottom, 36)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                .opacity((editorialRevealed || reduceMotion) ? 1 : 0.01)
                .offset(y: (editorialRevealed || reduceMotion) ? 0 : 8)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .onPlayPauseCommand {
            guard !panelStack.isPresented, optionsMenu == nil else { return }
            launchDirectPlay(for: target.playing, subtitle: target.subtitle)
        }
    }

    private func titleBackdrop(for shown: Card) -> some View {
        ZStack(alignment: .topTrailing) {
            Color.clear

            if let artURL = shown.background ?? shown.poster, !artURL.isEmpty {
                TVArtworkImage(
                    url: artURL,
                    fallbackURL: shown.poster,
                    label: "",
                    maxPixelSize: 1920,
                    contentMode: .fill,
                    alignment: .top
                )
                .frame(width: 1382, height: 1080)
                .clipped()
                .mask(
                    LinearGradient(
                        stops: [
                            .init(color: .clear, location: 0.0),
                            .init(color: .black, location: 0.40),
                            .init(color: .black, location: 1.0),
                        ],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                )
                .mask(
                    LinearGradient(
                        stops: [
                            .init(color: .clear, location: 0.0),
                            .init(color: .black, location: 0.45),
                            .init(color: .black, location: 1.0),
                        ],
                        startPoint: .bottom,
                        endPoint: .top
                    )
                )
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private var titleVignette: some View {
        GeometryReader { geo in
            ZStack {
                // Radial ellipse 56%×85% centered at (0.18, 0.52) matching desktop .tv-detail::before
                EllipticalGradient(
                    stops: [
                        .init(color: Color.black.opacity(0.74), location: 0.0),
                        .init(color: Color.black.opacity(0.48), location: 0.45),
                        .init(color: Color.black.opacity(0.18), location: 0.74),
                        .init(color: .clear, location: 1.0),
                    ],
                    center: .center,
                    startRadiusFraction: 0.0,
                    endRadiusFraction: 0.5
                )
                .frame(width: geo.size.width * 1.12, height: geo.size.height * 1.70)
                .position(x: geo.size.width * 0.18, y: geo.size.height * 0.52)

                // Directional leading-to-trailing legibility vignette
                LinearGradient(
                    stops: [
                        .init(color: Color.black.opacity(0.72), location: 0.0),
                        .init(color: Color.black.opacity(0.60), location: 0.20),
                        .init(color: Color.black.opacity(0.38), location: 0.36),
                        .init(color: Color.black.opacity(0.15), location: 0.50),
                        .init(color: .clear, location: 0.65),
                    ],
                    startPoint: .leading,
                    endPoint: .trailing
                )
            }
            .frame(width: geo.size.width, height: geo.size.height)
            .clipped()
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func editorialColumn(
        for shown: Card,
        target: (
            playing: Playing,
            label: String,
            systemImage: String,
            subtitle: String,
            episode: Episode?,
            resume: Resume?
        )
    ) -> some View {
        let synopsis = (title?.description ?? cachedInfo?.description)?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .tvDecodingHTMLEntities

        return VStack(alignment: .leading, spacing: 15) {
            // 1. Title Logo (max 480×170; fallback 54pt bold, -1.2 tracking, 3 lines)
            PolarTitleLogo(
                logoURL: shown.logo ?? card.logo,
                backdropURL: shown.background ?? card.background,
                title: shown.name,
                spot: .detailDark,
                maxHeight: 170,
                alignment: .bottomLeading,
                fallbackFont: .polar(54, weight: .bold, relativeTo: .largeTitle)
            )
            .tracking(PolarL10n.isArabicScriptActive ? 0 : -1.2)
            .lineLimit(3)
            .frame(maxWidth: 480, maxHeight: 170, alignment: .bottomLeading)
            .shadow(color: .black.opacity(0.40), radius: 18, y: 2)

            // 2. Deduplicated Facts Line (Genre · Year · Seasons/Runtime · Age · ★ Rating)
            if !detailFactsParts.isEmpty || resolvedCertification != nil {
                TVFactsLine(
                    parts: detailFactsParts,
                    certification: resolvedCertification,
                    font: TVTheme.detailFactsFont,
                    color: TVTheme.ink.opacity(0.88),
                    dotColor: TVTheme.ink3
                )
                .lineLimit(1)
                .editorialShadow()
            }

            // 3. Synopsis (max 4 lines, width 720)
            if let synopsis, !synopsis.isEmpty {
                Text(synopsis)
                    .font(TVTheme.detailSynopsisFont)
                    .foregroundStyle(TVTheme.ink2)
                    .lineSpacing(9)
                    .lineLimit(4)
                    .frame(maxWidth: 720, alignment: .leading)
                    .editorialShadow()
            }

            // 4. Credits (Starring first 3; Created by / Director first 2)
            if let title, !title.cast.isEmpty || !title.director.isEmpty {
                editorialCredits(for: title, kind: shown.kind)
                    .editorialShadow()
            }

            if let problem {
                Text(problem)
                    .font(.polar(19, weight: .medium, relativeTo: .callout))
                    .foregroundStyle(PolarColors.warning)
                    .lineLimit(2)
                    .editorialShadow()
            }

            // 5. Vertical Borderless Action Stack
            actionStack(for: shown, target: target)
                .padding(.top, 10)
        }
        .frame(width: 720, alignment: .leading)
    }

    private func editorialCredits(for title: Title, kind: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            if !title.cast.isEmpty {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(L10n.Detail.starring)
                        .foregroundStyle(TVTheme.ink3)
                        .fixedSize(horizontal: true, vertical: false)
                    Text(title.cast.prefix(3).map(\.tvDecodingHTMLEntities).joined(separator: ", "))
                        .foregroundStyle(TVTheme.ink2)
                        .lineLimit(1)
                }
            }
            if !title.director.isEmpty {
                let roleLabel = kind == "series" ? L10n.Detail.createdBy : L10n.Detail.director
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(roleLabel)
                        .foregroundStyle(TVTheme.ink3)
                        .fixedSize(horizontal: true, vertical: false)
                    Text(title.director.prefix(2).map(\.tvDecodingHTMLEntities).joined(separator: ", "))
                        .foregroundStyle(TVTheme.ink2)
                        .lineLimit(1)
                }
            }
        }
        .font(TVTheme.detailCreditsFont)
        .frame(maxWidth: 720, alignment: .leading)
    }

    private func actionStack(
        for shown: Card,
        target: (
            playing: Playing,
            label: String,
            systemImage: String,
            subtitle: String,
            episode: Episode?,
            resume: Resume?
        )
    ) -> some View {
        let saved = library.isSaved(shown.id)
        let isLaunchingPrimary = launchingVideoID == target.playing.videoId
        let episodesAvailable = (title?.episodes.isEmpty == false)

        return VStack(alignment: .leading, spacing: 6) {
            // 1. Play / Resume (Default Focus — keep focusable while series metadata loads)
            TVActionPill(
                label: target.label,
                systemImage: target.systemImage,
                isLoading: isLaunchingPrimary
            ) {
                guard !(isSeries && title == nil && problem == nil) else { return }
                launchDirectPlay(for: target.playing, subtitle: target.subtitle)
            }
            .disabled(launchingVideoID != nil)
            .focused($focusedAction, equals: .play)
            .prefersDefaultFocus(lastFocusedAction == .play, in: actionScope)

            // 2. Episodes (series only)
            if isSeries {
                TVActionPill(
                    label: L10n.Detail.episodes,
                    systemImage: "rectangle.stack"
                ) {
                    guard episodesAvailable else { return }
                    pushPanel(.episodes)
                }
                .focused($focusedAction, equals: .episodes)
                .prefersDefaultFocus(lastFocusedAction == .episodes, in: actionScope)
            }

            // 3. Choose Source
            TVActionPill(
                label: L10n.Detail.chooseSourceTitle,
                systemImage: "square.stack.3d.up"
            ) {
                guard !(isSeries && title == nil && problem == nil) else { return }
                pushPanel(.sources(target.playing, subtitle: target.subtitle))
            }
            .focused($focusedAction, equals: .chooseSource)
            .prefersDefaultFocus(lastFocusedAction == .chooseSource, in: actionScope)

            // 4. Add to Library ↔ In Library (in-place 0.16s crossfade)
            TVActionPill(
                label: saved ? L10n.Detail.inLibrary : L10n.Detail.addToLibrary,
                systemImage: saved ? "checkmark" : "plus",
                animateSwap: !reduceMotion
            ) {
                if reduceMotion {
                    _ = library.toggleSaved(card: shown)
                } else {
                    withAnimation(TVTheme.focus) {
                        _ = library.toggleSaved(card: shown)
                    }
                }
            }
            .focused($focusedAction, equals: .library)
            .prefersDefaultFocus(lastFocusedAction == .library, in: actionScope)

            // 5. Details
            TVActionPill(
                label: L10n.Detail.details,
                systemImage: "info.circle"
            ) {
                pushPanel(.details)
            }
            .disabled(title == nil && problem != nil)
            .focused($focusedAction, equals: .details)
            .prefersDefaultFocus(lastFocusedAction == .details, in: actionScope)

            // 6. More Options → anchored TVOptionsMenu
            TVActionPill(
                label: L10n.Detail.moreOptionsTitle,
                systemImage: "ellipsis"
            ) {
                openTitleMoreOptions(for: shown, target: target)
            }
            .background(
                GeometryReader { proxy in
                    Color.clear
                        .onAppear {
                            moreButtonFrame = proxy.frame(in: .named("tv-title-canvas"))
                        }
                        .onChange(of: proxy.frame(in: .named("tv-title-canvas"))) { _, frame in
                            moreButtonFrame = frame
                        }
                }
            )
            .focused($focusedAction, equals: .moreOptions)
            .prefersDefaultFocus(lastFocusedAction == .moreOptions, in: actionScope)
        }
        .focusSection()
        .focusScope(actionScope)
        .defaultFocus($focusedAction, .play)
    }

    // MARK: - Options Menu Wiring

    private func openTitleMoreOptions(
        for shown: Card,
        target: (
            playing: Playing,
            label: String,
            systemImage: String,
            subtitle: String,
            episode: Episode?,
            resume: Resume?
        )
    ) {
        let targetWatched = isWatched(target.resume)
        let hasResume = target.playing.resumeAt > 0
        var items: [TVMenuAction] = []

        items.append(
            TVMenuAction(
                id: "similar",
                title: L10n.Detail.moreLikeThis,
                icon: "square.grid.2x2",
                action: { pushPanel(.similar) }
            )
        )

        if isSeries, !episodeRatings.isEmpty {
            items.append(
                TVMenuAction(
                    id: "ratings",
                    title: L10n.Detail.Ratings.title,
                    icon: "star",
                    action: { pushPanel(.ratings) }
                )
            )
        }

        if !trailerExtraItems.isEmpty {
            items.append(
                TVMenuAction(
                    id: "extras",
                    title: L10n.Detail.trailersAndExtras,
                    icon: "film",
                    action: { pushPanel(.extras) }
                )
            )
        }

        items.append(
            TVMenuAction(
                id: "playlists",
                title: isInAnyPlaylist ? L10n.Browse.Menu.editPlaylists : L10n.Browse.Menu.addToPlaylist,
                icon: isInAnyPlaylist ? "checkmark" : "text.badge.plus",
                action: { pushPanel(.playlists) }
            )
        )

        items.append(
            TVMenuAction(
                id: "watched",
                title: targetWatched ? L10n.Detail.markUnwatched : L10n.Detail.markWatched,
                icon: targetWatched ? "eye.slash" : "checkmark",
                action: {
                    if targetWatched {
                        library.markUnwatched(videoId: target.playing.videoId)
                    } else {
                        library.markWatched(card: shown, episode: target.episode)
                    }
                    reloadProgress()
                }
            )
        )

        if hasResume {
            items.append(
                TVMenuAction(
                    id: "restart",
                    title: L10n.Detail.restart,
                    icon: "arrow.counterclockwise",
                    action: {
                        let restarted = Playing(
                            card: target.playing.card,
                            videoId: target.playing.videoId,
                            episode: target.playing.episode,
                            resumeAt: 0
                        )
                        launchDirectPlay(for: restarted, subtitle: target.subtitle)
                    }
                )
            )
        }

        if problem != nil {
            items.append(
                TVMenuAction(
                    id: "retry",
                    title: L10n.Common.tryAgain,
                    icon: "arrow.clockwise",
                    action: {
                        problem = nil
                        Task { await load(force: true) }
                    }
                )
            )
        }

        presentOptionsMenu(
            TitleOptionsMenuState(
                title: shown.name,
                subtitle: nil,
                anchorRect: moreButtonFrame ?? CGRect(x: TVTheme.inset, y: 700, width: 360, height: 54),
                actions: items
            )
        )
    }

    private func presentOptionsMenu(_ state: TitleOptionsMenuState) {
        if reduceMotion {
            optionsMenu = state
        } else {
            withAnimation(TVTheme.focus) {
                optionsMenu = state
            }
        }
    }

    private func dismissOptionsMenu() {
        if reduceMotion {
            optionsMenu = nil
        } else {
            withAnimation(TVTheme.focus) {
                optionsMenu = nil
            }
        }
        if !panelStack.isPresented {
            restoreBaseActionFocus()
        }
    }

    // MARK: - Panel Stack Builder (§5.4)

    private func pushPanel(_ panel: TitlePanel) {
        if reduceMotion {
            panelStack.push(panel)
        } else {
            withAnimation(TVTheme.panelIn) {
                panelStack.push(panel)
            }
        }
    }

    private func restoreBaseActionFocus() {
        let targetSlot = lastFocusedAction
        Task { @MainActor in
            await Task.yield()
            guard !panelStack.isPresented, optionsMenu == nil else { return }
            focusedAction = targetSlot
            try? await Task.sleep(for: .milliseconds(50))
            if focusedAction == nil && !panelStack.isPresented && optionsMenu == nil {
                focusedAction = targetSlot
            }
        }
    }

    @ViewBuilder
    private func panelView(for panel: TitlePanel, actions: TVPanelStackActions<TitlePanel>) -> some View {
        switch panel {
        case .episodes:
            if let title {
                TVEpisodesPanel(
                    title: title,
                    fallbackBackdrop: shownCard.background ?? shownCard.poster,
                    progress: progress,
                    episodeOrders: episodeOrders,
                    selectedOrderID: selectedOrderID,
                    loadedOrderResult: loadedOrderResult,
                    launchingVideoID: launchingVideoID,
                    hideThumbnailsForUnwatched: library.settings.hideEpisodeThumbs,
                    hideDescriptionsForUnwatched: library.settings.hideEpisodeDescriptions,
                    onPickOrder: { orderID in
                        Task { await selectEpisodeOrder(orderID) }
                    },
                    onOpenOrderMenu: { anchor, items in
                        presentOptionsMenu(
                            TitleOptionsMenuState(
                                title: L10n.Detail.Episode.orderTitle,
                                subtitle: title.card.name,
                                anchorRect: anchor,
                                actions: items
                            )
                        )
                    },
                    onPlay: { episode, resumable in
                        let epResume = progress[episode.id]
                        let epPlaying = Playing(
                            card: title.card,
                            videoId: episode.id,
                            episode: episode,
                            resumeAt: resumable ? resumeAt(epResume) : 0
                        )
                        launchDirectPlay(
                            for: epPlaying,
                            subtitle: Self.episodeSubtitle(for: episode, titleName: title.card.name)
                        )
                    },
                    onChooseSource: { episode in
                        let epResume = progress[episode.id]
                        let epPlaying = Playing(
                            card: title.card,
                            videoId: episode.id,
                            episode: episode,
                            resumeAt: resumeAt(epResume)
                        )
                        actions.push(
                            .sources(
                                epPlaying,
                                subtitle: Self.episodeSubtitle(for: episode, titleName: title.card.name)
                            )
                        )
                    },
                    onReadOverview: { episode in
                        let heading = episode.title.isEmpty
                            ? L10n.Media.episodeNumber(episode: Int(episode.episode))
                            : episode.title
                        let epCode = L10n.Media.seasonEpisode(
                            season: Int(episode.season),
                            episode: Int(episode.episode)
                        )
                        actions.push(
                            .text(
                                heading: heading,
                                subtitle: "\(title.card.name) · \(epCode)",
                                body: episode.overview ?? ""
                            )
                        )
                    },
                    onLongPressEpisode: { episode, anchor in
                        openEpisodeOptionsMenu(episode: episode, title: title, anchor: anchor, actions: actions)
                    },
                    onDismiss: actions.pop
                )
            }

        case let .sources(playing, subtitle):
            TVPanel(onDismiss: actions.pop) {
                VStack(alignment: .leading, spacing: 0) {
                    TVPanelHeader(
                        title: L10n.Detail.chooseASource,
                        subtitle: subtitle
                    )

                    TVSourceList(
                        playing: playing,
                        preloadedResponse: prefetchedSources[playing.videoId],
                        onPick: { source in
                            launchSource(playing: playing, source: source)
                        },
                        onResponseLoaded: { fetched in
                            prefetchedSources[playing.videoId] = fetched
                        }
                    )
                }
            }

        case .details:
            TVDetailsPanel(
                shown: shownCard,
                title: title,
                richInfo: richInfo,
                ratings: ratings,
                factsParts: detailFactsParts,
                certification: resolvedCertification,
                cast: castPeople,
                onSelectPerson: { person in
                    if person.personID != nil {
                        actions.push(.person(person))
                    }
                },
                onDismiss: actions.pop
            )

        case .similar:
            TVSimilarPanel(
                titleName: shownCard.name,
                collectionName: richInfo?.collection?.name,
                collectionCards: collectionCards.map { library.resolvedCard(for: $0) },
                similarCards: similarCards.map { library.resolvedCard(for: $0) },
                onSelectCard: { selected in
                    router.openDetail(library.resolvedCard(for: selected))
                },
                onPlayCard: { selected in
                    router.playCard(selected, library: library)
                },
                onDismiss: actions.pop
            )

        case .extras:
            TVExtrasPanel(
                titleName: shownCard.name,
                items: trailerExtraItems,
                onPlay: { item in
                    activeTrailer = TrailerPlaybackTarget(name: item.name, url: item.playableURL)
                },
                onDismiss: actions.pop
            )

        case .ratings:
            if let title {
                TVEpisodeRatingsPanel(
                    title: title,
                    ratings: episodeRatings,
                    onSelectEpisode: { episode in
                        let epResume = progress[episode.id]
                        let epPlaying = Playing(
                            card: title.card,
                            videoId: episode.id,
                            episode: episode,
                            resumeAt: resumeAt(epResume)
                        )
                        actions.push(
                            .sources(
                                epPlaying,
                                subtitle: Self.episodeSubtitle(for: episode, titleName: title.card.name)
                            )
                        )
                    },
                    onDismiss: actions.pop
                )
            }

        case .playlists:
            TVPlaylistsPanel(
                card: shownCard,
                onRename: { playlistID in
                    actions.push(.playlistName(playlistID: playlistID))
                },
                onNewPlaylist: {
                    actions.push(.playlistName(playlistID: nil))
                },
                onDismiss: actions.pop
            )

        case let .playlistName(playlistID):
            TVPlaylistNamePanel(
                card: shownCard,
                playlistID: playlistID,
                onDone: actions.pop
            )

        case let .person(person):
            TVPersonPanel(
                person: person,
                onOpenCard: { selected in
                    router.openDetail(library.resolvedCard(for: selected))
                },
                onPlayCard: { selected in
                    router.playCard(selected, library: library)
                },
                onDismiss: actions.pop
            )

        case let .text(heading, subtitle, body):
            TVTextPanel(
                heading: heading,
                subtitle: subtitle,
                text: body,
                onDismiss: actions.pop
            )
        }
    }

    private func openEpisodeOptionsMenu(
        episode: Episode,
        title: Title,
        anchor: CGRect?,
        actions: TVPanelStackActions<TitlePanel>
    ) {
        let epResume = progress[episode.id]
        let watched = isWatched(epResume)
        let inProgress = resumeAt(epResume) > 0
        let epCode = L10n.Media.seasonEpisode(season: Int(episode.season), episode: Int(episode.episode))
        let subtitle = Self.episodeSubtitle(for: episode, titleName: title.card.name)
        let epPlaying = Playing(
            card: title.card,
            videoId: episode.id,
            episode: episode,
            resumeAt: resumeAt(epResume)
        )

        var menuItems: [TVMenuAction] = [
            TVMenuAction(
                id: "ep-play",
                title: inProgress ? L10n.Detail.resume : L10n.Detail.play,
                icon: inProgress ? "arrow.counterclockwise" : "play.fill",
                action: {
                    launchDirectPlay(for: epPlaying, subtitle: subtitle)
                }
            ),
        ]

        if inProgress {
            menuItems.append(
                TVMenuAction(
                    id: "ep-restart",
                    title: L10n.Detail.restart,
                    icon: "arrow.counterclockwise",
                    action: {
                        let restarted = Playing(
                            card: title.card,
                            videoId: episode.id,
                            episode: episode,
                            resumeAt: 0
                        )
                        launchDirectPlay(for: restarted, subtitle: subtitle)
                    }
                )
            )
        }

        menuItems.append(
            TVMenuAction(
                id: "ep-sources",
                title: L10n.Detail.chooseSourceTitle,
                icon: "square.stack.3d.up",
                action: {
                    actions.push(.sources(epPlaying, subtitle: subtitle))
                }
            )
        )

        menuItems.append(
            TVMenuAction(
                id: "ep-watched",
                title: watched ? L10n.Detail.markUnwatched : L10n.Detail.markWatched,
                icon: watched ? "eye.slash" : "checkmark",
                action: {
                    if watched {
                        library.markUnwatched(videoId: episode.id)
                    } else {
                        library.markWatched(card: title.card, episode: episode)
                    }
                    reloadProgress()
                }
            )
        )

        if let overview = episode.overview?.trimmingCharacters(in: .whitespacesAndNewlines),
           overview.count >= 95 {
            menuItems.append(
                TVMenuAction(
                    id: "ep-more",
                    title: L10n.Detail.more,
                    icon: "text.alignleft",
                    action: {
                        let heading = episode.title.isEmpty
                            ? L10n.Media.episodeNumber(episode: Int(episode.episode))
                            : episode.title
                        actions.push(.text(heading: heading, subtitle: "\(title.card.name) · \(epCode)", body: overview))
                    }
                )
            )
        }

        presentOptionsMenu(
            TitleOptionsMenuState(
                title: episode.title.isEmpty ? epCode : episode.title,
                subtitle: epCode,
                anchorRect: anchor,
                actions: menuItems
            )
        )
    }

    // MARK: - Data Loading, Prefetch & Direct Play

    private func load(force: Bool) async {
        guard let client = library.client else { return }
        if !force, title != nil { return }

        let tintURL = shownCard.background ?? shownCard.poster
        Task {
            let extracted = await TVArtworkCache.dominantTint(for: tintURL)
            localTint = extracted
        }

        let cardKind = card.kind
        let cardId = card.id
        let hasExternalID = cardId.hasPrefix("tt")
        let shouldFetchRatings = library.settings.ratingsEnabled && hasExternalID

        async let richTask = Self.fetchRichMeta(client: client, kind: cardKind, id: cardId)
        async let ratingsTask: TitleRatings? = shouldFetchRatings
            ? await client.ratings(imdbId: cardId, kind: cardKind)
            : nil
        async let recommendTask: [Card] = (try? await client.recommend(kind: cardKind, id: cardId)) ?? []
        async let trailerTask: TrailerVideo? = hasExternalID
            ? await client.trailer(imdbId: cardId)
            : nil
        async let ordersTask: [EpisodeOrderOption] = (cardKind == "series" && hasExternalID)
            ? ((try? await client.episodeOrders(imdbId: cardId)) ?? [])
            : []
        async let epRatingsTask: [EpisodeRatingInfo] = (cardKind == "series" && hasExternalID)
            ? await client.episodeRatings(imdbId: cardId)
            : []

        let richResult = await richTask
        switch richResult {
        case let .success(loadedRich):
            richInfo = loadedRich
            title = loadedRich.title
            problem = nil
        case .failure:
            do {
                title = try await client.meta(kind: cardKind, id: cardId)
                problem = nil
            } catch {
                problem = PolarL10n.string(
                    "apple_player.tvTitleLoadFailedShort",
                    defaultValue: "Couldn't load details."
                )
            }
        }

        let loadedRatings = await ratingsTask
        if !Task.isCancelled {
            ratings = loadedRatings
        }

        let loadedTrailer = await trailerTask
        if !Task.isCancelled {
            trailerVideo = loadedTrailer
        }

        let loadedOrders = await ordersTask
        if !Task.isCancelled {
            episodeOrders = loadedOrders
        }

        let loadedEpRatings = await epRatingsTask
        if !Task.isCancelled {
            episodeRatings = loadedEpRatings
        }

        let recommended = await recommendTask
        if !Task.isCancelled {
            similarCards = recommended.filter { $0.id != card.id }
        }

        if let col = richInfo?.collection {
            let colItems = (try? await client.collection(collectionId: col.id)) ?? []
            if !Task.isCancelled {
                collectionCards = colItems
            }
        }

        if let updatedBG = title?.card.background ?? title?.card.poster, !updatedBG.isEmpty {
            library.updateAmbientTint(for: updatedBG, immediate: true)
            let extracted = await TVArtworkCache.dominantTint(for: updatedBG)
            if !Task.isCancelled {
                localTint = extracted
            }
        }

        reloadProgress()
    }

    private func selectEpisodeOrder(_ orderID: String?) async {
        selectedOrderID = orderID
        guard let orderID, let client = library.client else {
            loadedOrderResult = nil
            return
        }
        let externalID = (title?.card ?? card).id
        guard externalID.hasPrefix("tt") else {
            loadedOrderResult = nil
            return
        }
        if let result = try? await client.episodeOrder(imdbId: externalID, groupId: orderID),
           !Task.isCancelled,
           selectedOrderID == orderID {
            loadedOrderResult = result
        }
    }

    private func prefetchPrimarySources() async {
        guard let client = library.client else { return }
        if isSeries && title == nil { return }
        let target = primaryTarget.playing
        guard !target.videoId.isEmpty, prefetchedSources[target.videoId] == nil else { return }
        let fetched = await client.sources(
            kind: target.card.kind,
            videoId: target.videoId,
            device: library.deviceCapabilities(),
            runtimeSec: nil,
            connectionMbps: nil
        )
        guard !Task.isCancelled else { return }
        prefetchedSources[target.videoId] = fetched
    }

    private nonisolated static func fetchRichMeta(
        client: PolarClient,
        kind: String,
        id: String
    ) async -> Result<TitleRichInfo, Error> {
        do {
            return .success(try await client.metaRich(kind: kind, id: id))
        } catch {
            return .failure(error)
        }
    }

    private func reloadProgress() {
        guard let client = library.client else { return }
        let resolvedId = (title?.card ?? card).id
        let updated = Dictionary(
            client.progressFor(metaId: resolvedId).map { ($0.videoId, $0) },
            uniquingKeysWith: { a, _ in a }
        )
        progress = updated
    }

    /// Launches direct playback with the top-ranked stream when `autoPickSource` is enabled and a
    /// matching source is available, otherwise pushes the in-page Sources panel.
    private func launchDirectPlay(for playing: Playing, subtitle: String) {
        guard launchingVideoID == nil else { return }
        guard library.settings.autoPickSource, let client = library.client else {
            pushPanel(.sources(playing, subtitle: subtitle))
            return
        }

        if let cached = prefetchedSources[playing.videoId],
           let best = cached.sources.first(where: { !$0.source.otherEpisode }) {
            launchSource(playing: playing, source: best.source)
            return
        }

        launchingVideoID = playing.videoId
        Task {
            defer { launchingVideoID = nil }
            let response = await client.sources(
                kind: playing.card.kind,
                videoId: playing.videoId,
                device: library.deviceCapabilities(),
                runtimeSec: nil,
                connectionMbps: nil
            )
            guard !Task.isCancelled else { return }
            prefetchedSources[playing.videoId] = response
            if let best = response.sources.first(where: { !$0.source.otherEpisode }) {
                launchSource(playing: playing, source: best.source)
            } else {
                pushPanel(.sources(playing, subtitle: subtitle))
            }
        }
    }

    private func launchSource(playing: Playing, source: Source) {
        let resolved = latestPlaying(for: playing)
        if !panelStack.isEmpty {
            panelStack.removeAll { panel in
                if case .sources = panel { return true }
                return false
            }
        }
        directPlayTarget = DirectPlaybackTarget(playing: resolved, source: source)
    }

    private func latestPlaying(for playing: Playing) -> Playing {
        guard let client = library.client else { return playing }
        let latest = client.progressFor(metaId: playing.card.id)
            .first(where: { $0.videoId == playing.videoId })
        guard let latest else { return playing }
        let start = playing.resumeAt == 0 && resumeAt(latest) > 0 ? 0 : resumeAt(latest)
        return Playing(
            card: playing.card,
            videoId: playing.videoId,
            episode: playing.episode,
            resumeAt: start
        )
    }

    private static func episodeSubtitle(for episode: Episode, titleName: String) -> String {
        let code = "S\(episode.season) · E\(episode.episode)"
        if episode.title.isEmpty {
            return "\(titleName) · \(code)"
        }
        return "\(titleName) · \(code) · \(episode.title)"
    }

    private static func extraKindLabel(_ raw: String) -> String {
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "trailer": return L10n.Detail.trailer
        case "teaser": return PolarL10n.string("apple_detail.extraKindTeaser", defaultValue: "Teaser")
        case "clip": return PolarL10n.string("apple_detail.extraKindClip", defaultValue: "Clip")
        case "behind the scenes":
            return PolarL10n.string("apple_detail.extraKindBehindTheScenes", defaultValue: "Behind the Scenes")
        case "featurette": return PolarL10n.string("apple_detail.extraKindFeaturette", defaultValue: "Featurette")
        case "bloopers": return PolarL10n.string("apple_detail.extraKindBloopers", defaultValue: "Bloopers")
        default: return raw.isEmpty ? L10n.Detail.extraKindVideo : raw
        }
    }
}

// MARK: - Editorial Shadow Helper & Action Pill (§5.3)

private extension View {
    func editorialShadow() -> some View {
        self
            .shadow(color: Color.black.opacity(0.75), radius: 3, y: 1)
            .shadow(color: Color.black.opacity(0.55), radius: 14, y: 2)
    }
}

/// Borderless vertical action pill matching desktop TV mode's `ActionPill` (§5.3):
/// height `54`, min-width `360`, icon `24pt` + `14pt` gap + `TVTheme.actionFont`,
/// clear resting fill (`ink2`), focused fill swap (`focusFill` / `focusInk`) + `1.04` scale anchored leading.
private struct TVActionPill: View {
    let label: String
    let systemImage: String
    var isLoading: Bool = false
    var animateSwap: Bool = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                TVActionPillLeading(
                    systemImage: systemImage,
                    isLoading: isLoading,
                    animateSwap: animateSwap
                )

                Text(label)
                    .id(animateSwap ? label : "static-label")
                    .transition(animateSwap ? .opacity : .identity)
            }
        }
        .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 360, height: 54, anchor: .leading))
    }
}

private struct TVActionPillLeading: View {
    let systemImage: String
    let isLoading: Bool
    let animateSwap: Bool

    @Environment(\.isFocused) private var isFocused

    var body: some View {
        Group {
            if isLoading {
                ProgressView()
                    .scaleEffect(0.75)
                    .tint(isFocused ? TVTheme.focusInk : TVTheme.ink2)
            } else {
                Image(systemName: systemImage)
                    .font(.system(size: 22, weight: .semibold))
                    .id(animateSwap ? systemImage : "static-icon")
                    .transition(animateSwap ? .opacity : .identity)
            }
        }
        .frame(width: 24, height: 24, alignment: .center)
    }
}

/// Borderless circular icon button (56×56 or 68×68) with fill-swap focus for episode Sources & playlist Rename.
private struct TVCircleIconButtonStyle: ButtonStyle {
    var size: CGFloat = 56

    func makeBody(configuration: Configuration) -> some View {
        CircleBody(configuration: configuration, size: size)
    }

    private struct CircleBody: View {
        let configuration: Configuration
        let size: CGFloat

        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink3)
                .frame(width: size, height: size)
                .background(
                    Circle()
                        .fill(isFocused ? TVTheme.focusFill : .clear)
                )
                .scaleEffect(
                    configuration.isPressed
                        ? 0.94
                        : (isFocused && !reduceMotion ? 1.08 : 1.0)
                )
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .focusEffectDisabled()
        }
    }
}

// MARK: - Episodes Panel (§5.4)

private struct TVEpisodesPanel: View {
    let title: Title
    let fallbackBackdrop: String?
    let progress: [String: Resume]
    let episodeOrders: [EpisodeOrderOption]
    let selectedOrderID: String?
    let loadedOrderResult: EpisodeOrderResult?
    let launchingVideoID: String?
    let hideThumbnailsForUnwatched: Bool
    let hideDescriptionsForUnwatched: Bool
    let onPickOrder: (String?) -> Void
    let onOpenOrderMenu: (CGRect?, [TVMenuAction]) -> Void
    let onPlay: (Episode, Bool) -> Void
    let onChooseSource: (Episode) -> Void
    let onReadOverview: (Episode) -> Void
    let onLongPressEpisode: (Episode, CGRect?) -> Void
    let onDismiss: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var activeGroupID: String?
    @State private var seasonDebounceTask: Task<Void, Never>?
    @State private var orderButtonFrame: CGRect?
    @State private var didSetInitialFocus = false

    @FocusState private var focusedSeasonID: String?
    @FocusState private var focusedEpisodeID: String?
    @Namespace private var sideScope
    @Namespace private var listScope

    private var activeTarget: SeriesTarget? {
        upNextTarget(in: title, progress: progress)
    }

    private var groups: [EpisodeDisplayGroup] {
        if let result = loadedOrderResult, !result.groups.isEmpty {
            let byID = Dictionary(uniqueKeysWithValues: title.episodes.map { ($0.id, $0) })
            let mapped: [EpisodeDisplayGroup] = result.groups.enumerated().compactMap { index, group in
                let matched = group.episodes.compactMap { byID[$0] }
                guard !matched.isEmpty else { return nil }
                var numbers: [String: Int] = [:]
                for (offset, ep) in matched.enumerated() {
                    numbers[ep.id] = offset + 1
                }
                return EpisodeDisplayGroup(
                    id: "order:\(result.id):\(index)",
                    label: group.name,
                    episodes: matched,
                    displayNumbers: numbers
                )
            }
            if !mapped.isEmpty {
                return mapped
            }
        }

        let seasons = seasonNumbers(of: title)
        return seasons.map { seasonNum in
            let eps = title.episodes.filter { $0.season == seasonNum }
            let label = seasonNum == 0
                ? L10n.Media.specials
                : L10n.Media.seasonNumber(season: Int(seasonNum))
            let numbers = Dictionary(uniqueKeysWithValues: eps.map { ($0.id, Int($0.episode)) })
            return EpisodeDisplayGroup(
                id: "season:\(seasonNum)",
                label: label,
                episodes: eps,
                displayNumbers: numbers
            )
        }
    }

    private var currentGroup: EpisodeDisplayGroup? {
        if let activeGroupID, let match = groups.first(where: { $0.id == activeGroupID }) {
            return match
        }
        if let upNextID = activeTarget?.episode.id,
           let match = groups.first(where: { $0.episodes.contains { $0.id == upNextID } }) {
            return match
        }
        return groups.first
    }

    private var currentEpisodes: [Episode] {
        currentGroup?.episodes ?? []
    }

    private var entryEpisodeID: String? {
        if let upNextID = activeTarget?.episode.id,
           currentEpisodes.contains(where: { $0.id == upNextID }) {
            return upNextID
        }
        return currentEpisodes.first(where: isEpisodeReleased)?.id ?? currentEpisodes.first?.id
    }

    private var currentOrderLabel: String {
        if let selectedOrderID,
           let match = episodeOrders.first(where: { $0.id == selectedOrderID }) {
            return match.name
        }
        return L10n.Detail.Episode.asAired
    }

    var body: some View {
        TVPanel(onDismiss: onDismiss) {
            HStack(alignment: .top, spacing: 24) {
                sideColumn
                episodeListColumn
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .onAppear {
            if activeGroupID == nil {
                activeGroupID = currentGroup?.id
            }
            if !didSetInitialFocus {
                didSetInitialFocus = true
                Task { @MainActor in
                    await Task.yield()
                    if focusedEpisodeID == nil, let entry = entryEpisodeID {
                        focusedEpisodeID = entry
                    }
                    try? await Task.sleep(for: .milliseconds(50))
                    if focusedEpisodeID == nil, focusedSeasonID == nil, let entry = entryEpisodeID {
                        focusedEpisodeID = entry
                    }
                }
            }
        }
        .onChange(of: loadedOrderResult?.id) { _, _ in
            activeGroupID = currentGroup?.id
        }
        .onDisappear {
            seasonDebounceTask?.cancel()
            seasonDebounceTask = nil
        }
    }

    private var sideColumn: some View {
        VStack(alignment: .leading, spacing: 24) {
            PolarTitleLogo(
                logoURL: title.card.logo,
                backdropURL: title.card.background,
                title: title.card.name,
                spot: .detailDark,
                maxHeight: 112,
                alignment: .leading,
                fallbackFont: .polar(36, weight: .bold, relativeTo: .title2)
            )
            .lineLimit(2)
            .frame(maxWidth: 320, maxHeight: 112, alignment: .leading)

            if !episodeOrders.isEmpty {
                episodeOrderButton
            }

            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(groups) { group in
                        let isCurrent = group.id == currentGroup?.id
                        let isFocused = focusedSeasonID == group.id
                        Button {
                            seasonDebounceTask?.cancel()
                            activeGroupID = group.id
                        } label: {
                            HStack(spacing: 12) {
                                Text(group.label)
                                    .font(.polar(21, weight: .semibold, relativeTo: .callout))
                                    .foregroundStyle(
                                        isFocused ? TVTheme.focusInk : (isCurrent ? TVTheme.ink : TVTheme.ink2)
                                    )
                                    .lineLimit(1)

                                Spacer(minLength: 8)

                                Text(L10n.Detail.Episode.countLower(count: group.episodes.count))
                                    .font(.polar(17, weight: .medium, relativeTo: .caption))
                                    .foregroundStyle(
                                        (isFocused ? TVTheme.focusInk : TVTheme.ink2).opacity(0.70)
                                    )
                                    .lineLimit(1)
                                    .fixedSize(horizontal: true, vertical: false)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .buttonStyle(
                            TVRowButtonStyle(
                                cornerRadius: 27,
                                horizontalPadding: 20,
                                verticalPadding: 11,
                                minHeight: 54,
                                unfocusedFill: isCurrent ? TVTheme.fillQuiet : .clear,
                                focusedFill: TVTheme.focusFill,
                                focusedInk: TVTheme.focusInk,
                                scaleOnFocus: 1.0
                            )
                        )
                        .focused($focusedSeasonID, equals: group.id)
                        .prefersDefaultFocus(isCurrent, in: sideScope)
                        .accessibilityAddTraits(isCurrent ? .isSelected : [])
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 20)
            }
            .scrollClipDisabled()
            .contentMargins(.vertical, 24, for: .scrollContent)
            .mask {
                VStack(spacing: 0) {
                    LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                        .frame(height: 20)
                    Color.black
                    LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom)
                        .frame(height: 20)
                }
            }
        }
        .frame(width: 480, alignment: .topLeading)
        .padding(.leading, TVTheme.inset)
        .padding(.top, 116)
        .padding(.bottom, 44)
        .focusSection()
        .focusScope(sideScope)
        .onChange(of: focusedSeasonID) { _, newGroupID in
            seasonDebounceTask?.cancel()
            guard let newGroupID, newGroupID != activeGroupID else { return }
            if reduceMotion {
                activeGroupID = newGroupID
            } else {
                seasonDebounceTask = Task {
                    try? await Task.sleep(for: .milliseconds(180))
                    guard !Task.isCancelled else { return }
                    activeGroupID = newGroupID
                }
            }
        }
    }

    private var episodeOrderButton: some View {
        Button {
            var items: [TVMenuAction] = [
                TVMenuAction(
                    id: "order-default",
                    title: L10n.Detail.Episode.asAired,
                    icon: selectedOrderID == nil ? "checkmark" : nil,
                    action: { onPickOrder(nil) }
                ),
            ]
            for option in episodeOrders {
                items.append(
                    TVMenuAction(
                        id: "order-\(option.id)",
                        title: option.name,
                        icon: selectedOrderID == option.id ? "checkmark" : nil,
                        action: { onPickOrder(option.id) }
                    )
                )
            }
            onOpenOrderMenu(orderButtonFrame, items)
        } label: {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(L10n.Detail.Episode.orderTitle)
                        .font(.polar(15, weight: .semibold, relativeTo: .caption))
                        .opacity(0.70)
                    Text(currentOrderLabel)
                        .font(.polar(19, weight: .semibold, relativeTo: .callout))
                        .lineLimit(1)
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 16, weight: .semibold))
                    .opacity(0.75)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(
            TVRowButtonStyle(
                cornerRadius: 20,
                horizontalPadding: 18,
                verticalPadding: 12,
                minHeight: 60,
                unfocusedFill: TVTheme.fillQuiet,
                focusedFill: TVTheme.focusFill,
                focusedInk: TVTheme.focusInk,
                scaleOnFocus: 1.0
            )
        )
        .background(
            GeometryReader { proxy in
                Color.clear
                    .onAppear {
                        orderButtonFrame = proxy.frame(in: .named("tv-title-canvas"))
                    }
                    .onChange(of: proxy.frame(in: .named("tv-title-canvas"))) { _, rect in
                        orderButtonFrame = rect
                    }
            }
        )
    }

    private var episodeListColumn: some View {
        ScrollViewReader { proxy in
            ScrollView(.vertical, showsIndicators: false) {
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(currentEpisodes, id: \.id) { episode in
                        let epNum = currentGroup?.displayNumbers[episode.id] ?? Int(episode.episode)
                        let epResume = progress[episode.id]
                        let isUpNext = activeTarget?.episode.id == episode.id
                        let isEntry = episode.id == entryEpisodeID

                        TVEpisodeRow(
                            episode: episode,
                            displayEpisodeNumber: epNum,
                            fallbackBackdrop: fallbackBackdrop,
                            runtime: title.runtime,
                            resume: epResume,
                            isUpNext: isUpNext,
                            isLaunching: launchingVideoID == episode.id,
                            isRowFocused: focusedEpisodeID == episode.id,
                            hideThumbnailsForUnwatched: hideThumbnailsForUnwatched,
                            hideDescriptionsForUnwatched: hideDescriptionsForUnwatched,
                            focusBinding: $focusedEpisodeID,
                            listScope: listScope,
                            isPreferredDefault: isEntry,
                            onPlay: {
                                onPlay(episode, resumeAt(epResume) > 0)
                            },
                            onChooseSource: {
                                onChooseSource(episode)
                            },
                            onReadOverview: {
                                onReadOverview(episode)
                            },
                            onLongPress: { rect in
                                onLongPressEpisode(episode, rect)
                            }
                        )
                        .id(episode.id)
                    }
                }
                .padding(.top, 116)
                .padding(.bottom, 72)
                .padding(.leading, 18)
                .padding(.trailing, TVTheme.inset)
            }
            .scrollClipDisabled()
            .focusSection()
            .focusScope(listScope)
            .defaultFocus($focusedEpisodeID, entryEpisodeID)
            .onChange(of: focusedEpisodeID) { _, next in
                guard let next else { return }
                if reduceMotion {
                    proxy.scrollTo(next, anchor: .center)
                } else {
                    withAnimation(TVTheme.glide) {
                        proxy.scrollTo(next, anchor: .center)
                    }
                }
            }
            .onChange(of: currentGroup?.id) { _, _ in
                if let entry = entryEpisodeID {
                    proxy.scrollTo(entry, anchor: .center)
                }
            }
            .onAppear {
                if let entry = entryEpisodeID {
                    proxy.scrollTo(entry, anchor: .center)
                }
            }
        }
    }
}

// MARK: - Episode Row (§5.4 — Zero Still Pills, Zero Corner Checkmarks)

private struct TVEpisodeRow: View {
    let episode: Episode
    let displayEpisodeNumber: Int
    let fallbackBackdrop: String?
    let runtime: String?
    let resume: Resume?
    let isUpNext: Bool
    let isLaunching: Bool
    let isRowFocused: Bool
    let hideThumbnailsForUnwatched: Bool
    let hideDescriptionsForUnwatched: Bool
    var focusBinding: FocusState<String?>.Binding
    let listScope: Namespace.ID
    let isPreferredDefault: Bool
    let onPlay: () -> Void
    let onChooseSource: () -> Void
    let onReadOverview: () -> Void
    let onLongPress: (CGRect?) -> Void

    @State private var rowFrame: CGRect?
    @State private var suppressSelectUntil: Date = .distantPast

    private var released: Bool {
        isEpisodeReleased(episode)
    }

    private var watched: Bool {
        isWatched(resume)
    }

    private var inProgressFraction: Double? {
        guard let resume, resume.duration > 0, resume.position > 0, !watched else { return nil }
        return min(max(resume.position / resume.duration, 0), 1)
    }

    private var shouldBlurThumbnail: Bool {
        hideThumbnailsForUnwatched && !watched && inProgressFraction == nil
    }

    private var shouldHideOverview: Bool {
        hideDescriptionsForUnwatched && !watched && inProgressFraction == nil
    }

    private var kickerText: String {
        let epText = L10n.Detail.Episode.kickerUpper(episode: displayEpisodeNumber)
        if isUpNext {
            return "\(epText) · \(L10n.Browse.Continue.upNext.uppercased())"
        }
        return epText
    }

    private var titleText: String {
        let trimmed = episode.title.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? L10n.Media.episodeNumber(episode: displayEpisodeNumber) : trimmed
    }

    private var overviewText: String? {
        guard !shouldHideOverview,
              let trimmed = episode.overview?.trimmingCharacters(in: .whitespacesAndNewlines),
              !trimmed.isEmpty else {
            return nil
        }
        return trimmed
    }

    private var showMoreOverviewButton: Bool {
        guard let overviewText else { return false }
        return overviewText.count >= 95
    }

    private var metaLine: String {
        if !released {
            if let dateText = formattedRelease(episode.released) {
                return L10n.Detail.comingDate(date: dateText)
            }
            return L10n.Detail.notYetReleased
        }

        if let resume, !watched, let left = resume.tvRemainingText {
            if let dateText = formattedRelease(episode.released) {
                return "\(left) · \(dateText)"
            }
            return left
        }

        var parts: [String] = []
        if watched {
            parts.append(L10n.Detail.Episode.watched)
        }
        if let runtime, !runtime.isEmpty {
            parts.append(runtime)
        }
        if let dateText = formattedRelease(episode.released) {
            parts.append(dateText)
        }
        return parts.joined(separator: " · ")
    }

    var body: some View {
        HStack(alignment: .center, spacing: 14) {
            Button {
                guard Date() >= suppressSelectUntil else { return }
                onPlay()
            } label: {
                HStack(alignment: .center, spacing: 26) {
                    episodeStill

                    VStack(alignment: .leading, spacing: 5) {
                        Text(kickerText)
                            .font(.polar(15, weight: .bold, relativeTo: .caption))
                            .tracking(PolarL10n.isArabicScriptActive ? 0 : 1.0)
                            .foregroundStyle(TVTheme.ink3)
                            .lineLimit(1)

                        Text(titleText)
                            .font(.polar(22, weight: .semibold, relativeTo: .headline))
                            .foregroundStyle(watched ? TVTheme.ink2 : TVTheme.ink)
                            .lineLimit(1)

                        if let overviewText {
                            Text(overviewText)
                                .font(.polar(19, weight: .regular, relativeTo: .callout))
                                .foregroundStyle(TVTheme.ink2)
                                .lineSpacing(4)
                                .lineLimit(2)
                        }

                        if !metaLine.isEmpty {
                            Text(metaLine)
                                .font(.polar(17, weight: .regular, relativeTo: .caption))
                                .foregroundStyle(TVTheme.ink3)
                                .lineLimit(1)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .buttonStyle(
                TVRowButtonStyle(
                    cornerRadius: 24,
                    horizontalPadding: 14,
                    verticalPadding: 14,
                    minHeight: nil,
                    unfocusedFill: .clear,
                    focusedFill: Color.white.opacity(0.08),
                    focusedInk: TVTheme.ink,
                    scaleOnFocus: 1.0
                )
            )
            .disabled(!released)
            .opacity(released ? 1.0 : 0.45)
            .focused(focusBinding, equals: episode.id)
            .prefersDefaultFocus(isPreferredDefault, in: listScope)
            .onPlayPauseCommand {
                guard released else { return }
                onPlay()
            }
            .simultaneousGesture(
                LongPressGesture(minimumDuration: 0.5)
                    .onEnded { _ in
                        guard released else { return }
                        suppressSelectUntil = Date().addingTimeInterval(0.35)
                        onLongPress(rowFrame)
                    }
            )
            .background(
                GeometryReader { proxy in
                    Color.clear
                        .onAppear {
                            rowFrame = proxy.frame(in: .named("tv-title-canvas"))
                        }
                        .onChange(of: proxy.frame(in: .named("tv-title-canvas"))) { _, rect in
                            rowFrame = rect
                        }
                }
            )
            .accessibilityLabel("\(L10n.Media.episodeNumber(episode: displayEpisodeNumber)), \(titleText)")

            if showMoreOverviewButton {
                Button(L10n.Detail.more, action: onReadOverview)
                    .buttonStyle(TVPillButtonStyle(kind: .tab(selected: false), height: 44))
                    .accessibilityLabel(L10n.Detail.Episode.moreAbout(episode: displayEpisodeNumber))
            }

            if released {
                Button(action: onChooseSource) {
                    Image(systemName: "square.stack.3d.up")
                        .font(.system(size: 20, weight: .semibold))
                }
                .buttonStyle(TVCircleIconButtonStyle(size: 50))
                .accessibilityLabel(L10n.Detail.Episode.sourcesFor(episode: displayEpisodeNumber))
            }
        }
    }

    private var episodeStill: some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)

        return ZStack(alignment: .bottom) {
            if let thumbURL = episode.thumbnail ?? fallbackBackdrop, !thumbURL.isEmpty {
                PolarImage(
                    url: thumbURL,
                    fallbackURL: fallbackBackdrop,
                    maxPixelSize: 768,
                    contentMode: .fill,
                    placeholderIcon: "tv",
                    spoilerBlur: shouldBlurThumbnail
                )
            } else {
                TVArtworkImage(
                    url: nil,
                    label: L10n.Media.episodeNumber(episode: displayEpisodeNumber),
                    placeholderIcon: "tv"
                )
            }

            if let fraction = inProgressFraction {
                LinearGradient(
                    colors: [.clear, Color.black.opacity(0.70)],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 44)
                .overlay(alignment: .bottom) {
                    TVProgressBar(fraction: fraction, height: 4)
                        .padding(.horizontal, 14)
                        .padding(.bottom, 10)
                }
            }

            if isLaunching {
                ZStack {
                    Color.black.opacity(0.45)
                    ProgressView()
                        .tint(TVTheme.ink)
                }
            }
        }
        .frame(width: 336, height: 189)
        .clipShape(shape)
        .tvFocusRing(isRowFocused, cornerRadius: 12, shadow: true)
    }
}

// MARK: - Details Panel (§5.4)

private struct TVDetailsPanel: View {
    let shown: Card
    let title: Title?
    let richInfo: TitleRichInfo?
    let ratings: TitleRatings?
    let factsParts: [String]
    let certification: String?
    let cast: [TitlePersonTarget]
    let onSelectPerson: (TitlePersonTarget) -> Void
    let onDismiss: () -> Void

    @EnvironmentObject private var library: Library
    @FocusState private var focusedPersonID: String?
    @FocusState private var closeFocused: Bool
    @Namespace private var castScope

    private struct ScorePair: Identifiable {
        let id: String
        let label: String
        let value: String
    }

    private struct MetadataEntry: Identifiable {
        let id: String
        let label: String
        let value: String
    }

    /// Plain `label value` score pairs (zero third-party logos, icons, or brand marks).
    private var scorePairs: [ScorePair] {
        guard library.settings.ratingsEnabled, let ratings else { return [] }
        var pairs: [ScorePair] = []

        if library.settings.ratingsRottenTomatoes, let critics = ratings.rottenTomatoes, critics > 0 {
            pairs.append(
                ScorePair(
                    id: "critics",
                    label: PolarL10n.string("apple_player.tvScoreCritics", defaultValue: "Critics"),
                    value: "\(critics)%"
                )
            )
        }
        if library.settings.ratingsAudience, let audience = ratings.audience, audience > 0 {
            pairs.append(
                ScorePair(
                    id: "audience",
                    label: PolarL10n.string("apple_player.tvScoreAudience", defaultValue: "Audience"),
                    value: "\(audience)%"
                )
            )
        }
        if library.settings.ratingsMetacritic, let reviewScore = ratings.metacritic, reviewScore > 0 {
            pairs.append(
                ScorePair(
                    id: "reviews",
                    label: PolarL10n.string("apple_player.tvScoreReviews", defaultValue: "Reviews"),
                    value: "\(reviewScore)/100"
                )
            )
        }
        if let community = ratings.tmdb, community > 0 {
            pairs.append(
                ScorePair(
                    id: "community",
                    label: PolarL10n.string("apple_player.tvScoreCommunity", defaultValue: "Community"),
                    value: "\(community)%"
                )
            )
        }
        if library.settings.ratingsMal, let animeScore = ratings.mal, animeScore > 0 {
            pairs.append(
                ScorePair(
                    id: "anime",
                    label: PolarL10n.string("apple_player.tvScoreAnime", defaultValue: "Anime Score"),
                    value: String(format: "%.1f", animeScore)
                )
            )
        }
        return pairs
    }

    private var metadataEntries: [MetadataEntry] {
        var entries: [MetadataEntry] = []

        let genres = title?.genres ?? []
        if !genres.isEmpty {
            entries.append(
                MetadataEntry(
                    id: "genres",
                    label: L10n.Browse.genres,
                    value: genres.map { PolarCatalogL10n.genreLabel($0) }.joined(separator: ", ")
                )
            )
        }

        if let released = formattedRelease(richInfo?.released) ?? shown.releaseInfo,
           !released.isEmpty {
            entries.append(
                MetadataEntry(
                    id: "released",
                    label: shown.kind == "series" ? L10n.Detail.firstAired : L10n.Detail.released,
                    value: released
                )
            )
        }

        if let status = richInfo?.status?.trimmingCharacters(in: .whitespacesAndNewlines),
           !status.isEmpty {
            entries.append(
                MetadataEntry(
                    id: "status",
                    label: L10n.Detail.status,
                    value: status
                )
            )
        }

        if let runtime = title?.runtime?.trimmingCharacters(in: .whitespacesAndNewlines),
           !runtime.isEmpty {
            entries.append(
                MetadataEntry(
                    id: "runtime",
                    label: L10n.Detail.runtime,
                    value: runtime
                )
            )
        }

        if let title, !title.episodes.isEmpty {
            let seasons = Set(title.episodes.map(\.season).filter { $0 > 0 }).count
            let epCount = title.episodes.filter { $0.season > 0 }.count
            if seasons > 0 {
                let seasonText = seasons == 1
                    ? L10n.Media.seasonNumber(season: 1)
                    : L10n.Media.seasons(count: seasons)
                let epText = L10n.Detail.Episode.countLower(count: epCount > 0 ? epCount : title.episodes.count)
                entries.append(
                    MetadataEntry(
                        id: "seasons",
                        label: L10n.Detail.seasons,
                        value: L10n.Detail.seasonsAndEpisodes(seasons: seasonText, episodes: epText)
                    )
                )
            }
        }

        if let langCode = richInfo?.originalLanguage?.trimmingCharacters(in: .whitespacesAndNewlines),
           !langCode.isEmpty {
            entries.append(
                MetadataEntry(
                    id: "language",
                    label: L10n.Detail.language,
                    value: SourceFilterState.languageLabel(langCode)
                )
            )
        }

        if let studios = richInfo?.studios, !studios.isEmpty {
            entries.append(
                MetadataEntry(
                    id: "studios",
                    label: L10n.Detail.studio,
                    value: studios.prefix(4).joined(separator: ", ")
                )
            )
        }

        if let directors = title?.director, !directors.isEmpty {
            let label = shown.kind == "series"
                ? (directors.count == 1 ? L10n.Detail.creator : L10n.Detail.creators)
                : (directors.count == 1 ? L10n.Detail.director : L10n.Detail.directors)
            entries.append(
                MetadataEntry(
                    id: "creators",
                    label: label,
                    value: directors.joined(separator: ", ")
                )
            )
        }

        if let writers = richInfo?.writers, !writers.isEmpty {
            entries.append(
                MetadataEntry(
                    id: "writers",
                    label: L10n.Detail.writers,
                    value: writers.prefix(5).joined(separator: ", ")
                )
            )
        }

        if let awards = ratings?.awards?.trimmingCharacters(in: .whitespacesAndNewlines),
           !awards.isEmpty {
            entries.append(
                MetadataEntry(
                    id: "awards",
                    label: L10n.Detail.awards,
                    value: awards
                )
            )
        }

        return entries
    }

    var body: some View {
        TVPanel(onDismiss: onDismiss) {
            VStack(alignment: .leading, spacing: 0) {
                TVPanelHeader(title: shown.name, subtitle: L10n.Detail.details)

                ScrollView(.vertical, showsIndicators: false) {
                    VStack(alignment: .leading, spacing: 36) {
                        VStack(alignment: .leading, spacing: 18) {
                            if !factsParts.isEmpty || certification != nil {
                                TVFactsLine(
                                    parts: factsParts,
                                    certification: certification,
                                    font: TVTheme.detailFactsFont,
                                    color: TVTheme.ink,
                                    dotColor: TVTheme.ink3
                                )
                            }

                            if !scorePairs.isEmpty {
                                HStack(spacing: 28) {
                                    ForEach(scorePairs) { pair in
                                        HStack(spacing: 8) {
                                            Text(pair.label)
                                                .font(.polar(19, weight: .regular, relativeTo: .callout))
                                                .foregroundStyle(TVTheme.ink3)
                                            Text(pair.value)
                                                .font(.polar(20, weight: .semibold, relativeTo: .callout))
                                                .foregroundStyle(TVTheme.ink)
                                        }
                                        .accessibilityElement(children: .combine)
                                    }
                                }
                            }

                            if let tagline = richInfo?.tagline?.trimmingCharacters(in: .whitespacesAndNewlines),
                               !tagline.isEmpty {
                                Text(tagline)
                                    .font(.polar(21, weight: .medium, relativeTo: .callout).italic())
                                    .foregroundStyle(TVTheme.ink.opacity(0.85))
                            }

                            if let description = title?.description?.trimmingCharacters(in: .whitespacesAndNewlines),
                               !description.isEmpty {
                                Text(description)
                                    .font(TVTheme.detailSynopsisFont)
                                    .foregroundStyle(TVTheme.ink2)
                                    .lineSpacing(9)
                                    .frame(maxWidth: 1180, alignment: .leading)
                            }
                        }
                        .padding(.horizontal, TVTheme.inset)

                        if !metadataEntries.isEmpty {
                            let columns = [
                                GridItem(.flexible(), spacing: 48, alignment: .top),
                                GridItem(.flexible(), spacing: 48, alignment: .top),
                            ]
                            LazyVGrid(columns: columns, alignment: .leading, spacing: 16) {
                                ForEach(metadataEntries) { entry in
                                    HStack(alignment: .firstTextBaseline, spacing: 18) {
                                        Text(entry.label)
                                            .font(.polar(19, weight: .regular, relativeTo: .callout))
                                            .foregroundStyle(TVTheme.ink3)
                                            .frame(width: 164, alignment: .leading)

                                        Text(entry.value)
                                            .font(.polar(20, weight: .regular, relativeTo: .body))
                                            .foregroundStyle(TVTheme.ink)
                                            .frame(maxWidth: .infinity, alignment: .leading)
                                    }
                                    .accessibilityElement(children: .combine)
                                }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, TVTheme.inset)
                        }

                        if !cast.isEmpty {
                            VStack(alignment: .leading, spacing: 14) {
                                Text(L10n.Detail.cast.uppercased())
                                    .font(TVTheme.eyebrowFont)
                                    .tracking(PolarL10n.isArabicScriptActive ? 0 : 1.2)
                                    .foregroundStyle(TVTheme.ink3)
                                    .padding(.horizontal, TVTheme.inset)
                                    .accessibilityAddTraits(.isHeader)

                                ScrollView(.horizontal, showsIndicators: false) {
                                    LazyHStack(alignment: .top, spacing: 26) {
                                        ForEach(cast) { person in
                                            TVCastCircleButton(
                                                person: person,
                                                isFocused: focusedPersonID == person.id,
                                                onSelect: { onSelectPerson(person) }
                                            )
                                            .focused($focusedPersonID, equals: person.id)
                                            .prefersDefaultFocus(person.id == cast.first?.id, in: castScope)
                                        }
                                    }
                                    .padding(.horizontal, TVTheme.inset)
                                    .padding(.vertical, 22)
                                }
                                .scrollClipDisabled()
                                .focusSection()
                                .focusScope(castScope)
                                .defaultFocus($focusedPersonID, cast.first?.id)
                            }
                        } else {
                            Button(L10n.Common.close, action: onDismiss)
                                .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 220, height: 54, anchor: .leading))
                                .focused($closeFocused)
                                .padding(.horizontal, TVTheme.inset)
                                .padding(.vertical, 18)
                        }
                    }
                    .padding(.top, 10)
                    .padding(.bottom, 84)
                }
                .scrollClipDisabled()
            }
        }
        .onAppear {
            if cast.isEmpty {
                closeFocused = true
            } else if focusedPersonID == nil {
                focusedPersonID = cast.first?.id
            }
        }
    }
}

private struct TVCastCircleButton: View {
    let person: TitlePersonTarget
    let isFocused: Bool
    let onSelect: () -> Void

    private var initials: String {
        let parts = person.name.split(separator: " ").prefix(2)
        return parts.compactMap { $0.first.map(String.init) }.joined().uppercased()
    }

    var body: some View {
        Button(action: onSelect) {
            VStack(spacing: 14) {
                TVArtworkImage(
                    url: person.photo,
                    label: initials,
                    maxPixelSize: 320,
                    contentMode: .fill,
                    placeholderIcon: "person.fill"
                )
                .frame(width: 124, height: 124)
                .clipShape(Circle())
                .tvFocusRing(isFocused, cornerRadius: 62, shadow: true)

                VStack(spacing: 4) {
                    Text(person.name)
                        .font(.polar(19, weight: .semibold, relativeTo: .callout))
                        .foregroundStyle(isFocused ? TVTheme.ink : TVTheme.ink2)
                        .lineLimit(1)

                    if let character = person.character, !character.isEmpty {
                        Text(character)
                            .font(.polar(17, weight: .regular, relativeTo: .caption))
                            .foregroundStyle(TVTheme.ink3)
                            .lineLimit(1)
                    }
                }
                .frame(width: 148)
            }
        }
        .buttonStyle(TVArtworkButtonStyle(cornerRadius: 62, lift: 1.06, showRing: false))
        .accessibilityLabel(person.character.map { "\(person.name), \($0)" } ?? person.name)
    }
}

// MARK: - Person Filmography Panel (Replaces Modal Sheet)

private struct TVPersonPanel: View {
    let person: TitlePersonTarget
    let onOpenCard: (Card) -> Void
    let onPlayCard: (Card) -> Void
    let onDismiss: () -> Void

    @EnvironmentObject private var library: Library
    @State private var info: PersonPageInfo?
    @State private var loading = true
    @FocusState private var closeFocused: Bool

    private var initials: String {
        let parts = person.name.split(separator: " ").prefix(2)
        return parts.compactMap { $0.first.map(String.init) }.joined().uppercased()
    }

    var body: some View {
        TVPanel(onDismiss: onDismiss) {
            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 36) {
                    HStack(alignment: .center, spacing: 32) {
                        TVArtworkImage(
                            url: info?.photo ?? person.photo,
                            label: initials,
                            maxPixelSize: 480,
                            contentMode: .fill,
                            placeholderIcon: "person.fill"
                        )
                        .frame(width: 132, height: 132)
                        .clipShape(Circle())

                        VStack(alignment: .leading, spacing: 8) {
                            Text(info?.name ?? person.name)
                                .font(TVTheme.panelHeadingFont)
                                .tracking(-0.75)
                                .foregroundStyle(TVTheme.ink)

                            if let knownFor = info?.knownFor, !knownFor.isEmpty {
                                Text(knownFor)
                                    .font(TVTheme.panelSubFont)
                                    .foregroundStyle(TVTheme.ink2)
                            }

                            if let bio = info?.biography?.trimmingCharacters(in: .whitespacesAndNewlines),
                               !bio.isEmpty {
                                Text(bio)
                                    .font(TVTheme.detailSynopsisFont)
                                    .foregroundStyle(TVTheme.ink2)
                                    .lineSpacing(8)
                                    .lineLimit(4)
                                    .frame(maxWidth: 1120, alignment: .leading)
                            }
                        }
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, TVTheme.inset)
                    .padding(.top, 116)

                    if loading {
                        ProgressView()
                            .tint(TVTheme.ink)
                            .padding(.horizontal, TVTheme.inset)
                            .padding(.vertical, 32)
                            .focusable()
                            .focusEffectDisabled()
                    } else if let info {
                        let acting = info.acting.prefix(24).map { library.resolvedCard(for: $0) }
                        if !acting.isEmpty {
                            TVPosterRail(
                                title: L10n.Detail.Person.acting,
                                cards: Array(acting),
                                onSelect: onOpenCard,
                                onPlay: onPlayCard
                            )
                        }

                        let directing = info.directing.prefix(16).map { library.resolvedCard(for: $0) }
                        if !directing.isEmpty {
                            TVPosterRail(
                                title: L10n.Detail.Person.directing,
                                cards: Array(directing),
                                onSelect: onOpenCard,
                                onPlay: onPlayCard
                            )
                        }

                        if acting.isEmpty && directing.isEmpty {
                            VStack(alignment: .leading, spacing: 20) {
                                Text(L10n.Detail.Person.noTitles(name: info.name))
                                    .font(.polar(22, weight: .semibold, relativeTo: .callout))
                                    .foregroundStyle(TVTheme.ink3)

                                Button(L10n.Common.close, action: onDismiss)
                                    .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 220, height: 54, anchor: .leading))
                                    .focused($closeFocused)
                            }
                            .padding(.horizontal, TVTheme.inset)
                            .padding(.vertical, 18)
                            .onAppear { closeFocused = true }
                        }
                    } else {
                        VStack(alignment: .leading, spacing: 20) {
                            Text(L10n.Detail.Person.loadFailed)
                                .font(.polar(22, weight: .semibold, relativeTo: .callout))
                                .foregroundStyle(TVTheme.ink3)

                            Button(L10n.Common.close, action: onDismiss)
                                .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 220, height: 54, anchor: .leading))
                                .focused($closeFocused)
                        }
                        .padding(.horizontal, TVTheme.inset)
                        .padding(.vertical, 18)
                        .onAppear { closeFocused = true }
                    }
                }
                .padding(.bottom, 84)
            }
            .scrollClipDisabled()
        }
        .task(id: person.personID) {
            guard let personID = person.personID, let client = library.client else {
                loading = false
                return
            }
            defer { loading = false }
            info = try? await client.person(tmdbId: personID)
        }
    }
}

// MARK: - More Like This Panel (§5.4)

private struct TVSimilarPanel: View {
    let titleName: String
    let collectionName: String?
    let collectionCards: [Card]
    let similarCards: [Card]
    let onSelectCard: (Card) -> Void
    let onPlayCard: (Card) -> Void
    let onDismiss: () -> Void

    @FocusState private var closeFocused: Bool

    private var hasCollection: Bool {
        collectionCards.count >= 2
    }

    var body: some View {
        TVPanel(onDismiss: onDismiss) {
            VStack(alignment: .leading, spacing: 0) {
                TVPanelHeader(title: titleName, subtitle: L10n.Detail.moreLikeThis)

                if !hasCollection && similarCards.isEmpty {
                    VStack(alignment: .leading, spacing: 20) {
                        Text(L10n.Detail.noRelatedTitles)
                            .font(.polar(24, weight: .semibold, relativeTo: .title3))
                            .foregroundStyle(TVTheme.ink3)

                        Button(L10n.Common.close, action: onDismiss)
                            .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 220, height: 54, anchor: .leading))
                            .focused($closeFocused)
                    }
                    .padding(.horizontal, TVTheme.inset)
                    .padding(.vertical, 18)
                    .onAppear {
                        closeFocused = true
                    }
                    Spacer(minLength: 0)
                } else {
                    ScrollView(.vertical, showsIndicators: false) {
                        VStack(alignment: .leading, spacing: 40) {
                            if hasCollection {
                                TVPosterRail(
                                    title: collectionName ?? L10n.Detail.collection,
                                    cards: collectionCards,
                                    onSelect: onSelectCard,
                                    onPlay: onPlayCard
                                )
                            }

                            if !similarCards.isEmpty {
                                TVPosterRail(
                                    title: hasCollection ? L10n.Detail.moreLikeThis : nil,
                                    cards: similarCards,
                                    onSelect: onSelectCard,
                                    onPlay: onPlayCard
                                )
                            }
                        }
                        .padding(.top, 18)
                        .padding(.bottom, 84)
                    }
                    .scrollClipDisabled()
                }
            }
        }
    }
}

// MARK: - Trailers & Extras Panel (§5.4)

private struct TVExtrasPanel: View {
    let titleName: String
    let items: [TrailerExtraItem]
    let onPlay: (TrailerExtraItem) -> Void
    let onDismiss: () -> Void

    @FocusState private var focusedID: String?
    @Namespace private var extrasScope

    var body: some View {
        TVPanel(onDismiss: onDismiss) {
            VStack(alignment: .leading, spacing: 0) {
                TVPanelHeader(title: titleName, subtitle: L10n.Detail.trailersAndExtras)

                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: 24) {
                        ForEach(items) { item in
                            let isFocused = focusedID == item.id
                            Button {
                                onPlay(item)
                            } label: {
                                VStack(alignment: .leading, spacing: 14) {
                                    TVArtworkImage(
                                        url: item.thumbnailURL,
                                        label: item.name,
                                        maxPixelSize: 800,
                                        contentMode: .fill,
                                        placeholderIcon: "film"
                                    )
                                    .frame(width: 360, height: 202)
                                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                                    .tvFocusRing(isFocused, cornerRadius: 12, shadow: true)

                                    VStack(alignment: .leading, spacing: 4) {
                                        Text(item.name)
                                            .font(.polar(19, weight: .semibold, relativeTo: .callout))
                                            .foregroundStyle(isFocused ? TVTheme.ink : TVTheme.ink2)
                                            .lineLimit(2)

                                        let meta = [item.kind, item.detailText]
                                            .compactMap { $0 }
                                            .filter { !$0.isEmpty }
                                            .joined(separator: " · ")
                                        if !meta.isEmpty {
                                            Text(meta)
                                                .font(.polar(17, weight: .regular, relativeTo: .caption))
                                                .foregroundStyle(TVTheme.ink3)
                                                .lineLimit(1)
                                        }
                                    }
                                    .frame(width: 360, alignment: .leading)
                                }
                            }
                            .buttonStyle(TVArtworkButtonStyle(cornerRadius: 12, lift: 1.06, showRing: false))
                            .focused($focusedID, equals: item.id)
                            .prefersDefaultFocus(item.id == items.first?.id, in: extrasScope)
                            .onPlayPauseCommand {
                                onPlay(item)
                            }
                        }
                    }
                    .padding(.horizontal, TVTheme.inset)
                    .padding(.vertical, 24)
                }
                .scrollClipDisabled()
                .focusSection()
                .focusScope(extrasScope)
                .defaultFocus($focusedID, items.first?.id)

                Spacer(minLength: 0)
            }
        }
        .onAppear {
            if focusedID == nil {
                focusedID = items.first?.id
            }
        }
    }
}

// MARK: - Episode Ratings Panel (§5.4)

private struct TVEpisodeRatingsPanel: View {
    let title: Title
    let ratings: [EpisodeRatingInfo]
    let onSelectEpisode: (Episode) -> Void
    let onDismiss: () -> Void

    @FocusState private var focusedCellID: String?
    @Namespace private var ratingsScope

    private struct RatedSeason: Identifiable {
        let id: UInt32
        let entries: [EpisodeRatingInfo]
    }

    private var ratedSeasons: [RatedSeason] {
        let grouped = Dictionary(grouping: ratings, by: \.season)
        return grouped.keys.sorted().map { seasonNum in
            let sorted = (grouped[seasonNum] ?? []).sorted { $0.episode < $1.episode }
            return RatedSeason(id: seasonNum, entries: sorted)
        }
    }

    private var episodeLookup: [String: Episode] {
        Dictionary(
            title.episodes.map { ("\($0.season):\($0.episode)", $0) },
            uniquingKeysWith: { first, _ in first }
        )
    }

    private var firstCellID: String? {
        guard let firstSeason = ratedSeasons.first, let firstEp = firstSeason.entries.first else { return nil }
        return "\(firstSeason.id):\(firstEp.episode)"
    }

    var body: some View {
        TVPanel(onDismiss: onDismiss) {
            VStack(alignment: .leading, spacing: 0) {
                TVPanelHeader(title: L10n.Detail.Ratings.title, subtitle: title.card.name)

                ScrollView(.vertical, showsIndicators: false) {
                    VStack(alignment: .leading, spacing: 20) {
                        ForEach(ratedSeasons) { season in
                            VStack(alignment: .leading, spacing: 6) {
                                Text(L10n.Media.seasonNumber(season: Int(season.id)).uppercased())
                                    .font(TVTheme.eyebrowFont)
                                    .tracking(PolarL10n.isArabicScriptActive ? 0 : 1.2)
                                    .foregroundStyle(TVTheme.ink3)
                                    .padding(.horizontal, TVTheme.inset)

                                ScrollView(.horizontal, showsIndicators: false) {
                                    HStack(spacing: 12) {
                                        ForEach(season.entries, id: \.episode) { entry in
                                            let cellID = "\(entry.season):\(entry.episode)"
                                            let isFocused = focusedCellID == cellID
                                            let episode = episodeLookup[cellID]
                                            Button {
                                                if let episode {
                                                    onSelectEpisode(episode)
                                                }
                                            } label: {
                                                VStack(alignment: .center, spacing: 4) {
                                                    Text(L10n.Detail.Ratings.epShort(episode: Int(entry.episode)))
                                                        .font(.polar(15, weight: .semibold, relativeTo: .caption))
                                                        .foregroundStyle(isFocused ? TVTheme.focusInk.opacity(0.65) : TVTheme.ink3)
                                                    Text(String(format: "%.1f", entry.rating))
                                                        .font(.polar(22, weight: .bold, relativeTo: .headline).monospacedDigit())
                                                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                                                }
                                            }
                                            .buttonStyle(TVRatingCellButtonStyle())
                                            .disabled(episode == nil)
                                            .focused($focusedCellID, equals: cellID)
                                            .prefersDefaultFocus(cellID == firstCellID, in: ratingsScope)
                                        }
                                    }
                                    .padding(.horizontal, TVTheme.inset)
                                    .padding(.vertical, 18)
                                }
                                .scrollClipDisabled()
                                .focusSection()
                            }
                        }
                    }
                    .padding(.top, 14)
                    .padding(.bottom, 84)
                }
                .scrollClipDisabled()
                .focusScope(ratingsScope)
                .defaultFocus($focusedCellID, firstCellID)
            }
        }
        .onAppear {
            if focusedCellID == nil {
                focusedCellID = firstCellID
            }
        }
    }
}

private struct TVRatingCellButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        CellBody(configuration: configuration)
    }

    private struct CellBody: View {
        let configuration: Configuration
        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .frame(width: 104, height: 68)
                .background(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(isFocused ? TVTheme.focusFill : TVTheme.fillRest)
                )
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .focusEffectDisabled()
        }
    }
}

// MARK: - Playlists Panel & Playlist Name Panel (§5.4)

private struct TVPlaylistsPanel: View {
    let card: Card
    let onRename: (String) -> Void
    let onNewPlaylist: () -> Void
    let onDismiss: () -> Void

    @EnvironmentObject private var library: Library
    @FocusState private var focusedID: String?
    @Namespace private var playlistsScope

    private var defaultRowID: String {
        library.playlists.first?.id ?? "new-playlist"
    }

    var body: some View {
        TVPanel(onDismiss: onDismiss) {
            VStack(alignment: .leading, spacing: 0) {
                TVPanelHeader(title: L10n.Browse.Menu.addToPlaylist, subtitle: card.name)

                ScrollView(.vertical, showsIndicators: false) {
                    VStack(alignment: .leading, spacing: 10) {
                        ForEach(library.playlists, id: \.id) { playlist in
                            let included = playlist.items.contains { $0.id == card.id }
                            let isFocused = focusedID == playlist.id

                            HStack(spacing: 12) {
                                Button {
                                    if included {
                                        library.removeFromPlaylist(playlistId: playlist.id, itemId: card.id)
                                    } else {
                                        library.addToPlaylist(playlistId: playlist.id, card: card)
                                    }
                                } label: {
                                    HStack(spacing: 18) {
                                        ZStack {
                                            Circle()
                                                .fill(
                                                    included
                                                        ? (isFocused ? TVTheme.focusInk : TVTheme.ink)
                                                        : (isFocused ? TVTheme.focusInk.opacity(0.14) : TVTheme.fillQuiet)
                                                )
                                            if included {
                                                Image(systemName: "checkmark")
                                                    .font(.system(size: 14, weight: .bold))
                                                    .foregroundStyle(isFocused ? TVTheme.focusFill : TVTheme.focusInk)
                                            }
                                        }
                                        .frame(width: 28, height: 28)

                                        Text(playlist.name)
                                            .font(.polar(22, weight: .semibold, relativeTo: .headline))
                                            .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                                            .lineLimit(1)

                                        Spacer(minLength: 16)

                                        Text(L10n.Library.itemCount(count: playlist.items.count))
                                            .font(.polar(18, weight: .medium, relativeTo: .caption))
                                            .foregroundStyle(
                                                (isFocused ? TVTheme.focusInk : TVTheme.ink2).opacity(0.70)
                                            )
                                            .fixedSize(horizontal: true, vertical: false)
                                    }
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                }
                                .buttonStyle(
                                    TVRowButtonStyle(
                                        cornerRadius: 30,
                                        horizontalPadding: 20,
                                        verticalPadding: 12,
                                        minHeight: 60,
                                        unfocusedFill: .clear,
                                        focusedFill: TVTheme.focusFill,
                                        focusedInk: TVTheme.focusInk,
                                        scaleOnFocus: 1.0
                                    )
                                )
                                .focused($focusedID, equals: playlist.id)
                                .prefersDefaultFocus(playlist.id == defaultRowID, in: playlistsScope)

                                Button {
                                    onRename(playlist.id)
                                } label: {
                                    Image(systemName: "pencil")
                                        .font(.system(size: 20, weight: .semibold))
                                }
                                .buttonStyle(TVCircleIconButtonStyle(size: 60))
                                .accessibilityLabel(L10n.Detail.Tv.renameTarget(name: playlist.name))
                            }
                        }

                        Button(action: onNewPlaylist) {
                            let isFocused = focusedID == "new-playlist"
                            HStack(spacing: 18) {
                                ZStack {
                                    Circle()
                                        .fill(isFocused ? TVTheme.focusInk.opacity(0.14) : TVTheme.fillQuiet)
                                    Image(systemName: "plus")
                                        .font(.system(size: 15, weight: .bold))
                                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink2)
                                }
                                .frame(width: 28, height: 28)

                                Text(L10n.Detail.Tv.newPlaylist)
                                    .font(.polar(22, weight: .semibold, relativeTo: .headline))
                                    .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink2)
                                    .lineLimit(1)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .buttonStyle(
                            TVRowButtonStyle(
                                cornerRadius: 30,
                                horizontalPadding: 20,
                                verticalPadding: 12,
                                minHeight: 60,
                                unfocusedFill: .clear,
                                focusedFill: TVTheme.focusFill,
                                focusedInk: TVTheme.focusInk,
                                scaleOnFocus: 1.0
                            )
                        )
                        .focused($focusedID, equals: "new-playlist")
                        .prefersDefaultFocus("new-playlist" == defaultRowID, in: playlistsScope)
                    }
                    .frame(maxWidth: 840, alignment: .leading)
                    .padding(.horizontal, TVTheme.inset)
                    .padding(.top, 18)
                    .padding(.bottom, 84)
                }
                .scrollClipDisabled()
                .focusSection()
                .focusScope(playlistsScope)
                .defaultFocus($focusedID, defaultRowID)
            }
        }
        .onAppear {
            if focusedID == nil {
                focusedID = defaultRowID
            }
        }
    }
}

private struct TVPlaylistNamePanel: View {
    let card: Card
    let playlistID: String?
    let onDone: () -> Void

    @EnvironmentObject private var library: Library
    @State private var nameText: String = ""
    @State private var didSeedName = false

    private var editingPlaylist: PlaylistRecord? {
        guard let playlistID else { return nil }
        return library.playlist(id: playlistID)
    }

    private var canSave: Bool {
        !nameText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        TVPanel(onDismiss: onDone) {
            VStack(alignment: .leading, spacing: 0) {
                TVPanelHeader(
                    title: editingPlaylist != nil
                        ? L10n.Detail.Tv.renamePlaylistTitle
                        : L10n.Detail.Tv.newPlaylist,
                    subtitle: editingPlaylist?.name ?? L10n.Detail.Tv.startsWith(title: card.name)
                )

                VStack(alignment: .leading, spacing: 20) {
                    TVSearchField(
                        text: $nameText,
                        placeholder: L10n.Detail.Tv.playlistNamePlaceholder,
                        onSubmit: save
                    )

                    TVKeyboard(
                        text: $nameText,
                        maxLength: 60,
                        allowCaps: true,
                        onSubmit: save
                    )

                    Button(action: save) {
                        HStack(spacing: 12) {
                            Image(systemName: "checkmark")
                                .font(.system(size: 20, weight: .semibold))
                            Text(editingPlaylist != nil ? L10n.Common.save : L10n.Detail.Tv.createPlaylist)
                        }
                    }
                    .buttonStyle(TVPillButtonStyle(kind: .heroPrimary, height: 54, anchor: .leading))
                    .disabled(!canSave)
                    .padding(.top, 8)
                }
                .frame(width: 620, alignment: .leading)
                .padding(.horizontal, TVTheme.inset)

                Spacer(minLength: 0)
            }
        }
        .onAppear {
            if !didSeedName {
                didSeedName = true
                if let editingPlaylist {
                    nameText = editingPlaylist.name
                }
            }
        }
    }

    private func save() {
        let trimmed = nameText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        if let editingPlaylist {
            if trimmed != editingPlaylist.name, let client = library.client {
                _ = try? client.playlistRename(id: editingPlaylist.id, name: trimmed)
                try? client.flush()
                library.refreshLocalState()
                Task { await library.syncIfSignedIn() }
            }
        } else {
            _ = library.createPlaylist(name: trimmed, firstCard: card)
        }
        onDone()
    }
}

// MARK: - Full-Screen Text Reader Panel (§5.4)

private struct TVTextPanel: View {
    let heading: String
    let subtitle: String?
    let text: String
    let onDismiss: () -> Void

    @FocusState private var closeFocused: Bool

    var body: some View {
        TVPanel(onDismiss: onDismiss) {
            VStack(alignment: .leading, spacing: 0) {
                TVPanelHeader(title: heading, subtitle: subtitle)

                ScrollView(.vertical, showsIndicators: false) {
                    VStack(alignment: .leading, spacing: 32) {
                        Text(text)
                            .font(.polar(23, weight: .regular, relativeTo: .body))
                            .foregroundStyle(TVTheme.ink2)
                            .lineSpacing(10)
                            .frame(maxWidth: 1120, alignment: .leading)

                        Button(L10n.Common.close, action: onDismiss)
                            .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 220, height: 54, anchor: .leading))
                            .focused($closeFocused)
                    }
                    .padding(.horizontal, TVTheme.inset)
                    .padding(.top, 18)
                    .padding(.bottom, 84)
                }
                .scrollClipDisabled()
            }
        }
        .onAppear {
            closeFocused = true
        }
    }
}

// MARK: - Native Trailer Video Player (Never Writes Library Watch Progress)

private struct TVTrailerPlayerView: View {
    let title: String
    let url: URL

    @Environment(\.dismiss) private var dismiss
    @State private var player: AVPlayer

    init(title: String, url: URL) {
        self.title = title
        self.url = url
        _player = State(initialValue: AVPlayer(url: url))
    }

    var body: some View {
        VideoPlayer(player: player)
            .ignoresSafeArea()
            .onAppear {
                player.play()
            }
            .onDisappear {
                player.pause()
                player.replaceCurrentItem(with: nil)
            }
            .onExitCommand {
                dismiss()
            }
            .accessibilityLabel(title)
    }
}

// MARK: - Series Target, Season Order & Progress Helpers

/// Primary Play / Resume target for a series, resolved from watch history (`upNext`).
struct SeriesTarget {
    let episode: Episode
    let playing: Playing
    let label: String
}

@MainActor
func upNextTarget(in title: Title, progress: [String: Resume]) -> SeriesTarget? {
    guard !title.episodes.isEmpty else { return nil }
    let regular = title.episodes.filter { $0.season > 0 }
    let candidates = regular.isEmpty ? title.episodes : regular
    let latestRegular = candidates.compactMap { progress[$0.id] }.max { $0.updatedAt < $1.updatedAt }
    let latestAny = title.episodes.compactMap { progress[$0.id] }.max { $0.updatedAt < $1.updatedAt }

    if let latestAny, !isWatched(latestAny), latestAny.position > 0,
       let current = title.episodes.first(where: { $0.id == latestAny.videoId }) {
        let playing = Playing(card: title.card, videoId: current.id, episode: current, resumeAt: latestAny.position)
        let epCode = L10n.Media.seasonEpisode(season: Int(current.season), episode: Int(current.episode))
        return SeriesTarget(
            episode: current,
            playing: playing,
            label: PolarL10n.format("apple_player.tvResumeEpisode", defaultValue: "Resume %1$@", epCode)
        )
    }

    if let latest = latestRegular ?? latestAny,
       let idx = candidates.firstIndex(where: { $0.id == latest.videoId }) {
        let after = candidates[(idx + 1)...].first { !isWatched(progress[$0.id]) && isEpisodeReleased($0) }
        if let next = after ?? candidates.first(where: { !isWatched(progress[$0.id]) && isEpisodeReleased($0) }) {
            let start = resumeAt(progress[next.id])
            let playing = Playing(card: title.card, videoId: next.id, episode: next, resumeAt: start)
            let epCode = L10n.Media.seasonEpisode(season: Int(next.season), episode: Int(next.episode))
            let label = start > 0
                ? PolarL10n.format("apple_player.tvResumeEpisode", defaultValue: "Resume %1$@", epCode)
                : PolarL10n.format("apple_player.tvPlayEpisode", defaultValue: "Play %1$@", epCode)
            return SeriesTarget(episode: next, playing: playing, label: label)
        }
    }

    guard let first = candidates.first(where: isEpisodeReleased) ?? candidates.first else { return nil }
    let start = resumeAt(progress[first.id])
    let epCode = L10n.Media.seasonEpisode(season: Int(first.season), episode: Int(first.episode))
    let label: String
    if start > 0 {
        label = PolarL10n.format("apple_player.tvResumeEpisode", defaultValue: "Resume %1$@", epCode)
    } else if first.season == 1, first.episode == 1, latestAny == nil {
        label = PolarL10n.format("apple_player.tvPlayEpisode", defaultValue: "Play %1$@", epCode)
    } else {
        label = PolarL10n.format("apple_player.tvPlayEpisode", defaultValue: "Play %1$@", epCode)
    }
    return SeriesTarget(
        episode: first,
        playing: Playing(card: title.card, videoId: first.id, episode: first, resumeAt: start),
        label: label
    )
}

/// A show's season numbers in order, specials (season 0) last.
func seasonNumbers(of title: Title) -> [UInt32] {
    let numbers: Set<UInt32> = Set(title.episodes.map { (episode: Episode) -> UInt32 in episode.season })
    return numbers.sorted { (a: UInt32, b: UInt32) -> Bool in seasonOrder(a) < seasonOrder(b) }
}

/// Where a season sorts: its number, specials after every other.
private func seasonOrder(_ season: UInt32) -> UInt32 {
    season == 0 ? UInt32.max : season
}

/// Whether a video has reached the 92% watched threshold.
func isWatched(_ resume: Resume?) -> Bool {
    guard let resume, resume.duration > 0 else { return false }
    return resume.position / resume.duration >= watchedThreshold
}

/// Where to start a video again: from its progress, unless it was watched to the end.
func resumeAt(_ resume: Resume?) -> Double {
    guard let resume, resume.duration > 0, !isWatched(resume) else { return 0 }
    return resume.position
}

func resumeLabel(for resume: Resume?) -> String {
    resumeAt(resume) > 0 ? L10n.Detail.resume : L10n.Detail.play
}

@MainActor
private enum ReleaseDateParser {
    static let isoFractional: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    static let iso: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f
    }()

    static let localDay: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = .autoupdatingCurrent
        f.dateFormat = "yyyy-MM-dd"
        return f
    }()

    static func parse(_ raw: String?) -> Date? {
        guard let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else { return nil }
        if let d = isoFractional.date(from: raw) { return d }
        if let d = iso.date(from: raw) { return d }
        return localDay.date(from: String(raw.prefix(10)))
    }
}

@MainActor
private func isEpisodeReleased(_ episode: Episode) -> Bool {
    guard let date = ReleaseDateParser.parse(episode.released) else { return true }
    return date <= Date()
}

@MainActor
private func formattedRelease(_ raw: String?) -> String? {
    guard let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else { return nil }
    if let date = ReleaseDateParser.parse(raw) {
        return PolarL10n.shared.formatShortDate(date)
    }
    return raw
}
