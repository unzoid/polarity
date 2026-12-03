import PolarKit
import SwiftUI

/// The title sheet's body (`src/phone/TitleBody.tsx`, and `AnimeTitle.tsx` for anime): the art pinned across
/// the top at 16:9 with Close on it, then, scrolling beneath, the name and its facts, Play (or Resume) and
/// Download across the width, where you are, what it's about, who's in it, a row of actions, then tabs:
/// Episodes, Ratings, More Like This, and an anime's Details.
struct TitleDetailView: View {
    enum DetailTab: String, Identifiable {
        case episodes = "Episodes"
        case moreLikeThis = "More Like This"
        case details = "Details"
        var id: String { rawValue }
    }

    let card: Card
    var anime: AnimeCard? = nil
    @Bindable var model: AppModel
    var inDrawer: Bool = false
    var onClose: (() -> Void)? = nil
    var onBack: (() -> Void)? = nil
    var onDragChanged: ((CGFloat) -> Void)? = nil
    var onDragEnded: ((CGFloat, CGFloat) -> Void)? = nil

    @Environment(\.titleDrawer) private var drawer
    /// The sheet's motion is over: the tab's content (most of the page) is built only then.
    @Environment(\.drawerSettled) private var settled

    @State private var title: Title?
    @State private var playTarget: PlayTargetInfo?
    @State private var ratings: TitleRatings?
    @State private var related: [Card] = []
    @State private var progressByVideo: [String: Resume] = [:]
    @State private var selectedSeason: UInt32 = 1
    @State private var selectedTab: DetailTab = .episodes
    /// Where the tab just chosen sits from the last one, so its content slides in from that side.
    @State private var tabEdge: Edge = .trailing
    @Namespace private var tabUnderline
    @Environment(\.motionReduced) private var motionReduced
    @State private var expandOverview = false
    @State private var expandCast = false
    @State private var sourceSheet: SourceSheetRequest?
    @State private var offlinePlayback: PlaybackSessionRequest?
    @State private var showingPlaylistPicker = false
    @State private var animeIdentity: AnimeShowIdentity?
    @State private var animeDetails: AnimeDetailsInfo?
    @State private var flagsBySeason: [UInt32: EpisodeFlagSet] = [:]
    @State private var episodeRatings: [String: EpisodeRatingInfo] = [:]
    @State private var showingRatings = false
    @State private var batchDownloading = false
    @State private var batchNotice: String?
    @State private var saveHaptic = 0
    @State private var loadingMeta = true

    private static let sheetBackground = Color(red: 0.085, green: 0.085, blue: 0.095)

    private var activeCard: Card {
        title?.card ?? card
    }

    private var isSeries: Bool {
        activeCard.kind == "series"
    }

    private var isAnime: Bool {
        anime != nil || animeIdentity?.isAnime == true
    }

    private var ratingGrid: RatingGridModel {
        RatingGridModel(episodes: title?.episodes ?? [], ratings: episodeRatings)
    }

    private var hasRatingsGrid: Bool {
        isSeries && !episodeRatings.isEmpty && ratingGrid.worthShowing
    }

    private var availableTabs: [DetailTab] {
        var list: [DetailTab] = []
        if isSeries { list.append(.episodes) }
        list.append(.moreLikeThis)
        if isAnime, animeDetails != nil || anime != nil { list.append(.details) }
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
        guard let raw = title?.runtime else { return nil }
        let digits = raw.components(separatedBy: CharacterSet.decimalDigits.inverted).joined()
        guard let mins = Double(digits), mins > 0 else { return nil }
        return mins * 60.0
    }

    private var runtimeLabel: String? {
        if let rt = title?.runtime, !rt.isEmpty { return rt }
        if let d = anime?.duration ?? animeDetails?.duration { return "\(d)m" }
        return nil
    }

    var body: some View {
        VStack(spacing: 0) {
            pinnedMediaHeader

            ScrollView(showsIndicators: false) {
                VStack(alignment: .leading, spacing: 14) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(activeCard.name)
                            .font(.polar(24, weight: .bold))
                            .tracking(-0.4)
                            .foregroundStyle(.white)
                            .lineLimit(2)

                        if let sub = animeSubtitle {
                            Text(sub)
                                .font(.polar(13, weight: .medium))
                                .foregroundStyle(.white.opacity(0.55))
                                .lineLimit(1)
                        }

                        factsRow

                        if let ratings {
                            ratingsStrip(ratings)
                                .padding(.top, 2)
                        }

                        if let airing = airingLine {
                            Text(airing)
                                .font(.polar(13, weight: .semibold).monospacedDigit())
                                .foregroundStyle(PolarColors.accent)
                                .padding(.top, 2)
                        }
                    }

                    primaryButtons

                    if let resume = activeResume, resume.duration > 0 {
                        resumeIndicator(resume)
                    } else if playTarget?.kind == .next, let sub = primarySubtitle {
                        Text(sub)
                            .font(.polar(.subheadline, weight: .bold))
                            .foregroundStyle(.white)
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

                    iconActionBar
                        .padding(.top, 4)

                    if let batchNotice {
                        Text(batchNotice)
                            .font(.polar(.caption))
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
        }
        .background(Self.sheetBackground.ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
        .fullScreenCover(item: $sourceSheet) { request in
            SourcesOverlayView(request: request, model: model)
        }
        .fullScreenCover(isPresented: $showingRatings) {
            EpisodeRatingsOverlay(showName: activeCard.name, grid: ratingGrid, onOpen: openEpisode)
        }
        .sheet(isPresented: $showingPlaylistPicker) {
            PlaylistPickerSheet(card: activeCard, model: model)
                .preferredColorScheme(.dark)
                .tint(PolarColors.accent)
        }
        .fullScreenCover(item: $offlinePlayback) { playback in
            PlayerView(request: playback, model: model)
        }
        .task(id: card.id) {
            selectedTab = isSeries ? .episodes : .moreLikeThis
            await loadDetails()
        }
        .task(id: "\(card.id)|\(selectedSeason)|\(animeIdentity?.malId ?? 0)") {
            await loadFlags(for: selectedSeason)
        }
    }

    // MARK: Pinned 16:9 media header, pulled down to close

    private var headerArt: String? {
        activeCard.background ?? anime?.background ?? activeCard.poster ?? anime?.poster
    }

    private var pinnedMediaHeader: some View {
        ZStack(alignment: .top) {
            Color.black
            PolarImage(url: headerArt, maxPixelSize: 1200)
                .frame(maxWidth: .infinity)
                .frame(height: 222)
                .clipped()

            LinearGradient(
                colors: [Color.black.opacity(0.45), .clear, Self.sheetBackground.opacity(0.35)],
                startPoint: .top,
                endPoint: .bottom
            )
            .frame(height: 222)

            if inDrawer {
                HStack {
                    if let onBack {
                        mediaButton("chevron.left", label: "Back", action: onBack)
                    }
                    Spacer()
                    if let onClose {
                        mediaButton("xmark", label: "Close", action: onClose)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.top, 12)
            }
        }
        .frame(height: 222)
        .clipped()
        .contentShape(Rectangle())
        .gesture(
            inDrawer
                ? DragGesture(minimumDistance: 8, coordinateSpace: .global)
                    .onChanged { value in
                        onDragChanged?(max(0, value.translation.height))
                    }
                    .onEnded { value in
                        onDragEnded?(max(0, value.translation.height), value.predictedEndTranslation.height)
                    }
                : nil
        )
    }

    private func mediaButton(_ icon: String, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.polar(15, weight: .bold))
                .foregroundStyle(.white)
                .frame(width: 34, height: 34)
                .background(Color.black.opacity(0.6), in: Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }

    // MARK: Facts, scores, airing

    private var animeSubtitle: String? {
        guard let anime else { return nil }
        let name = activeCard.name.lowercased()
        let candidates = [anime.titleRomaji, anime.titleEnglish, anime.titleNative]
        return candidates.compactMap { $0 }.first { !$0.isEmpty && $0.lowercased() != name }
    }

    private var factsRow: some View {
        HStack(spacing: 8) {
            if let score = anime?.score {
                HStack(spacing: 3) {
                    Image(systemName: "star.fill").font(.polar(9))
                    Text(String(format: "%.1f", score)).monospacedDigit()
                }
                .font(.polar(12, weight: .bold))
                .foregroundStyle(.black)
                .padding(.horizontal, 6)
                .padding(.vertical, 2.5)
                .background(PolarColors.imdbGold, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
            }

            if let year = activeCard.releaseInfo.flatMap({ $0.firstMatch(of: /\d{4}/).map { String($0.output) } }) {
                fact(year)
            }

            if let rated = ratings?.rated, !rated.isEmpty {
                Text(rated)
                    .font(.polar(11, weight: .bold))
                    .foregroundStyle(.white.opacity(0.85))
                    .padding(.horizontal, 5)
                    .padding(.vertical, 2)
                    .overlay(RoundedRectangle(cornerRadius: 3, style: .continuous).strokeBorder(Color.white.opacity(0.45), lineWidth: 0.8))
            }

            if isSeries, !seasons.isEmpty {
                let regularSeasons = seasons.filter { $0 > 0 }
                let eps = title?.episodes.filter { $0.season > 0 }.count ?? 0
                fact(regularSeasons.count > 1 ? "\(regularSeasons.count) Seasons" : "\(eps) Episode\(eps == 1 ? "" : "s")")
            } else if let runtime = runtimeLabel {
                fact(runtime)
            }

            if let format = anime?.format ?? animeDetails?.format {
                fact(Self.formatLabel(format))
            }

            if let status = anime?.status ?? animeDetails?.status {
                fact(Self.statusLabel(status))
            }

            if anime == nil, ratings?.imdb == nil, let rating = activeCard.rating, !rating.isEmpty {
                ImdbRatingBadge(rating: rating)
            }
        }
        .lineLimit(1)
    }

    private func fact(_ text: String) -> some View {
        Text(text)
            .font(.polar(.subheadline, weight: .medium))
            .foregroundStyle(.white.opacity(0.74))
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
            let code = s == 0 ? "Special \(e)" : "S\(s):E\(e)"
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
    /// on; Download and Sources always list them.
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
            autoStart: play && model.settings.autoPickSource
        )
    }

    private var primaryButtons: some View {
        let primaryLabel = playTarget?.label ?? "Play"
        let completedOffline = model.downloadForVideo(primaryVideoId).flatMap { $0.state == .done ? $0 : nil }
        let dlLabel: String = {
            if let s = playTarget?.season, let e = playTarget?.episode {
                return s == 0 ? "Download Special \(e)" : "Download S\(s):E\(e)"
            }
            return "Download"
        }()

        return VStack(spacing: 8) {
            Button {
                if let completedOffline {
                    offlinePlayback = completedOffline.asPlaybackRequest(resumeAt: playTarget?.resumeAt ?? 0)
                } else {
                    sourceSheet = makePrimarySourceRequest(play: true)
                }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: completedOffline != nil ? "arrow.down.circle.fill" : "play.fill")
                        .font(.polar(18, weight: .bold))
                    Text(completedOffline != nil ? "Play Offline" : primaryLabel)
                        .font(.polar(16, weight: .bold))
                }
                .foregroundStyle(.black)
                .frame(maxWidth: .infinity)
                .frame(height: 44)
                .background(Color.white, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
            }
            .buttonStyle(PosterPressStyle())
            .accessibilityIdentifier("detail.play")

            Button {
                sourceSheet = makePrimarySourceRequest()
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "arrow.down.to.line")
                        .font(.polar(16, weight: .semibold))
                    Text(dlLabel)
                        .font(.polar(16, weight: .semibold))
                }
                .foregroundStyle(.white)
                .frame(maxWidth: .infinity)
                .frame(height: 44)
                .background(Color.white.opacity(0.16), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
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
                    .foregroundStyle(.white)
            }
            HStack(spacing: 10) {
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Color.white.opacity(0.2))
                        Capsule()
                            .fill(PolarColors.accent)
                            .frame(width: geo.size.width * min(max(resume.progressFraction, 0.02), 1.0))
                    }
                }
                .frame(height: 4)

                Text("\(remaining)m left")
                    .font(.polar(.caption, weight: .medium).monospacedDigit())
                    .foregroundStyle(.white.opacity(0.62))
            }
        }
    }

    // MARK: Synopsis & credits

    private func overviewSection(_ text: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(text)
                .font(.polar(14))
                .lineSpacing(3)
                .foregroundStyle(.white.opacity(0.88))
                .lineLimit(expandOverview ? nil : 3)
            if text.count > 140 {
                Button(expandOverview ? "Less" : "… more") {
                    withAnimation(.easeOut(duration: 0.2)) {
                        expandOverview.toggle()
                    }
                }
                .font(.polar(.caption, weight: .semibold))
                .foregroundStyle(.white.opacity(0.55))
            }
        }
    }

    @ViewBuilder
    private var creditsLines: some View {
        let cast = title?.cast ?? []
        let crew = title?.director ?? []
        let studios = animeDetails?.studios ?? []
        let genres = anime?.genres.isEmpty == false ? anime!.genres : (isAnime ? title?.genres ?? [] : [])
        if !cast.isEmpty || !crew.isEmpty || !studios.isEmpty || !genres.isEmpty {
            VStack(alignment: .leading, spacing: 3) {
                if !studios.isEmpty {
                    creditLine("Studio: \(studios.prefix(3).joined(separator: ", "))")
                }
                if !genres.isEmpty {
                    creditLine("Genres: \(genres.prefix(5).joined(separator: ", "))")
                }
                if !cast.isEmpty {
                    let shown = expandCast ? cast : Array(cast.prefix(3))
                    HStack(alignment: .firstTextBaseline, spacing: 0) {
                        creditLine("Cast: \(shown.joined(separator: ", "))")
                        if !expandCast && cast.count > 3 {
                            Button(" … more") {
                                withAnimation(.easeOut(duration: 0.18)) { expandCast = true }
                            }
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(.white.opacity(0.75))
                        }
                    }
                }
                if !crew.isEmpty {
                    let role = isSeries ? (crew.count > 1 ? "Creators" : "Creator") : (crew.count > 1 ? "Directors" : "Director")
                    creditLine("\(role): \(crew.prefix(3).joined(separator: ", "))")
                }
            }
        }
    }

    private func creditLine(_ text: String) -> some View {
        Text(text)
            .font(.polar(.caption))
            .foregroundStyle(.white.opacity(0.52))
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

            actionGlyphButton(icon: "square.stack.3d.up", label: "Sources") {
                sourceSheet = makePrimarySourceRequest()
            }

            if isSeries && !seasonEpisodes.isEmpty {
                actionGlyphButton(
                    icon: batchDownloading ? "hourglass" : "arrow.down.to.line",
                    label: batchDownloading ? "Downloading" : (selectedSeason == 0 ? "Download Specials" : "Download S\(selectedSeason)")
                ) {
                    Task { await downloadSeason() }
                }
                .disabled(batchDownloading)
            }
        }
        .frame(maxWidth: .infinity)
    }

    private func actionGlyphButton(icon: String, label: String, active: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 6) {
                Image(systemName: icon)
                    .font(.polar(22, weight: .regular))
                    .foregroundStyle(active ? PolarColors.accent : .white)
                    .frame(height: 26)
                    .contentTransition(.symbolEffect(.replace))
                    .symbolEffect(.bounce, value: active)
                Text(label)
                    .font(.polar(11, weight: .medium))
                    .foregroundStyle(.white.opacity(0.65))
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 6)
        }
        .buttonStyle(PosterPressStyle())
    }

    // MARK: Tabs

    private var tabsBar: some View {
        VStack(spacing: 0) {
            Rectangle().fill(Color.white.opacity(0.12)).frame(height: 0.5)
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
                                                .fill(PolarColors.accent)
                                                .matchedGeometryEffect(id: "underline", in: tabUnderline)
                                        }
                                    }
                                Text(tab.rawValue)
                                    .font(.polar(15, weight: .bold))
                                    .foregroundStyle(isSelected ? .white : .white.opacity(0.52))
                            }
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
                        flags: flagsBySeason[selectedSeason] ?? EpisodeFlagSet(),
                        ratings: episodeRatings.mapValues(\.rating),
                        runtime: runtimeLabel,
                        upNextId: playTarget?.videoId,
                        isAnime: isAnime,
                        allEpisodes: title?.episodes ?? [],
                        onShowRatings: hasRatingsGrid ? { showingRatings = true } : nil,
                        model: model,
                        onPlay: openEpisode
                    )
                }
            }
        case .moreLikeThis:
            moreLikeThisGrid
        case .details:
            AnimeDetailsPanel(anime: anime, details: animeDetails, title: title)
        }
    }

    private func openEpisode(_ ep: Episode) {
        if let offline = model.downloadForVideo(ep.id), offline.state == .done {
            offlinePlayback = offline.asPlaybackRequest(resumeAt: progressByVideo[ep.id]?.position ?? 0)
        } else {
            sourceSheet = SourceSheetRequest(
                card: activeCard,
                videoId: ep.id,
                subtitle: "S\(ep.season):E\(ep.episode) · \(ep.title)",
                season: ep.season,
                episode: ep.episode,
                episodeTitle: ep.title,
                resumeAt: progressByVideo[ep.id]?.position ?? 0,
                runtimeSec: estimatedRuntimeSeconds,
                episodes: title?.episodes ?? [],
                isAnime: isAnime,
                autoStart: model.settings.autoPickSource
            )
        }
    }

    // MARK: More Like This

    private var moreLikeThisGrid: some View {
        let cols = Array(repeating: GridItem(.flexible(), spacing: 8), count: 3)
        let items = related.filter { $0.id != card.id }
        return Group {
            if items.isEmpty && loadingMeta {
                LazyVGrid(columns: cols, spacing: 10) {
                    ForEach(0..<9, id: \.self) { _ in
                        PolarSkeleton(cornerRadius: 6).aspectRatio(2.0 / 3.0, contentMode: .fit)
                    }
                }
            } else if items.isEmpty {
                Text("Nothing similar found yet.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(.white.opacity(0.5))
                    .padding(.vertical, 24)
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
                                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        }
                        .buttonStyle(PosterPressStyle())
                        .accessibilityLabel(item.name)
                    }
                }
            }
        }
    }

    // MARK: Loading

    private func loadDetails() async {
        guard let client = model.client else { return }
        loadingMeta = true

        let localProgress = client.progressFor(metaId: card.id)
        progressByVideo = Dictionary(localProgress.map { ($0.videoId, $0) }, uniquingKeysWith: { a, _ in a })
        if card.kind != "series" {
            playTarget = client.playTargetForMovie(metaId: card.id)
        }

        async let metaTask = try? client.meta(kind: card.kind, id: card.id)
        async let identityTask = client.animeShowInfo(id: card.id)
        async let relatedTask = try? client.recommend(kind: card.kind, id: card.id)

        let loadedMeta = await metaTask
        title = loadedMeta
        loadingMeta = false

        if let loadedMeta, card.kind == "series" {
            if let target = try? await client.playTargetForSeries(metaId: card.id) {
                playTarget = target
                if target.kind == .start, let hint = anime?.seasonHint, loadedMeta.episodes.contains(where: { $0.season == hint }) {
                    // Not started: an anime opened from its season's card opens on that season.
                    selectedSeason = hint
                } else if let targetSeason = target.season {
                    selectedSeason = targetSeason
                }
            } else if let firstSeason = loadedMeta.episodes.first(where: { $0.season > 0 })?.season ?? loadedMeta.episodes.first?.season {
                selectedSeason = firstSeason
            }
        }

        let identity = await identityTask
        animeIdentity = identity
        let imdbId = card.id.hasPrefix("tt") ? card.id : identity.imdbId

        let kind = card.kind
        let wantsDetails = anime != nil || identity.isAnime
        let anilistId = anime?.anilistId ?? identity.anilistId
        let malId = anime?.malId ?? identity.malId
        async let ratingsTask = Self.fetchRatings(client, imdbId: imdbId, kind: kind)
        async let episodeRatingsTask = Self.fetchEpisodeRatings(client, imdbId: kind == "series" ? imdbId : nil)
        async let detailsTask = wantsDetails ? Self.fetchAnimeDetails(client, anilistId: anilistId, malId: malId) : nil

        ratings = await ratingsTask
        related = await relatedTask ?? []
        let perEpisode = await episodeRatingsTask
        episodeRatings = Dictionary(perEpisode.map { ("\($0.season):\($0.episode)", $0) }, uniquingKeysWith: { a, _ in a })
        animeDetails = await detailsTask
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

    /// Filler and recap marks for `season`, from the MAL entry that season maps to (each season of a show is
    /// its own anime on MAL; the first season's numbers would mark the wrong episodes in the rest).
    private func loadFlags(for season: UInt32) async {
        guard let client = model.client, flagsBySeason[season] == nil else { return }
        guard let identity = animeIdentity, identity.isAnime || anime != nil else { return }
        let mapped = identity.seasons.first { $0.season == season }?.malId
        let fallback = (identity.seasons.count <= 1 || season <= 1) ? (anime?.malId ?? identity.malId) : nil
        guard let malId = mapped ?? fallback else { return }
        let titles = [anime?.titleEnglish, anime?.titleRomaji, activeCard.name].compactMap { $0 }
        let flags = await client.animeEpisodeFlags(malId: malId, titles: titles)
        flagsBySeason[season] = EpisodeFlagSet(filler: Set(flags.filler), recap: Set(flags.recap))
    }

    private func downloadSeason() async {
        guard let client = model.client else { return }
        batchDownloading = true
        batchNotice = nil
        var queued = 0
        for ep in seasonEpisodes {
            if model.downloadForVideo(ep.id) != nil { continue }
            if EpisodeState(ep, progress: nil).unreleased { continue }
            let sources = await client.sources(
                kind: "series",
                videoId: ep.id,
                device: model.currentDeviceCapabilities(),
                runtimeSec: estimatedRuntimeSeconds,
                connectionMbps: nil
            )
            if let best = sources.sources.first(where: { !$0.source.otherEpisode })?.source {
                let req = SourceSheetRequest(
                    card: activeCard,
                    videoId: ep.id,
                    subtitle: "S\(ep.season):E\(ep.episode) · \(ep.title)",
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

/// An anime's Details tab (`AnimeTitle.tsx`: AnimeCharacters + AnimeDetails): characters and their voices,
/// then the facts AniList keeps and its tags.
struct AnimeDetailsPanel: View {
    let anime: AnimeCard?
    let details: AnimeDetailsInfo?
    let title: Title?

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            if let chars = details?.characters, !chars.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Characters & Voice Actors")
                        .font(.polar(17, weight: .bold))
                        .foregroundStyle(.white)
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
                                                .overlay(Circle().strokeBorder(Color.black, lineWidth: 2))
                                                .offset(x: 6, y: 6)
                                        }
                                    }
                                    Text(ch.name)
                                        .font(.polar(12, weight: .semibold))
                                        .foregroundStyle(.white)
                                        .lineLimit(1)
                                        .padding(.top, 4)
                                    if let va = ch.voiceJaName ?? ch.voiceEnName {
                                        Text(va)
                                            .font(.polar(11))
                                            .foregroundStyle(.white.opacity(0.55))
                                            .lineLimit(1)
                                    }
                                    Text(ch.role.capitalized)
                                        .font(.polar(10, weight: .semibold))
                                        .foregroundStyle(.white.opacity(0.38))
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
                                .foregroundStyle(.white.opacity(0.55))
                            Spacer(minLength: 12)
                            Text(value)
                                .font(.polar(14, weight: .semibold))
                                .foregroundStyle(.white)
                                .multilineTextAlignment(.trailing)
                        }
                        .padding(.vertical, 10)
                        Rectangle().fill(Color.white.opacity(0.08)).frame(height: 0.5)
                    }
                }
            }

            if let tags = details?.tags, !tags.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Tags")
                        .font(.polar(17, weight: .bold))
                        .foregroundStyle(.white)
                    FlowLayout(spacing: 6) {
                        ForEach(tags.prefix(20), id: \.self) { tag in
                            Text(tag)
                                .font(.polar(12, weight: .medium))
                                .foregroundStyle(.white.opacity(0.8))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 5)
                                .background(Color.white.opacity(0.09), in: Capsule())
                        }
                    }
                }
            }

            if details == nil && anime == nil {
                Text("No details known yet.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(.white.opacity(0.5))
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

/// Wraps chips onto as many lines as they need.
struct FlowLayout: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var line: CGFloat = 0
        var widest: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > 0 && x + size.width > width {
                y += line + spacing
                x = 0
                line = 0
            }
            x += size.width + spacing
            line = max(line, size.height)
            widest = max(widest, x - spacing)
        }
        return CGSize(width: min(widest, width), height: y + line)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var line: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > bounds.minX && x + size.width > bounds.maxX {
                y += line + spacing
                x = bounds.minX
                line = 0
            }
            view.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
            x += size.width + spacing
            line = max(line, size.height)
        }
    }
}
