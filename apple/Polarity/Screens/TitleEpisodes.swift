import PolarKit
import SwiftUI

/// Filler and recap marks for one season's episode numbers (Settings → Anime can skip fillers).
struct EpisodeFlagSet: Equatable {
    var filler: Set<UInt32> = []
    var recap: Set<UInt32> = []
    var isEmpty: Bool { filler.isEmpty && recap.isEmpty }
}

/// The three ways a season lists (`useEpisodeLayout`): side by side, listed, and the compact numbered grid
/// (desk/EpisodeGrid.tsx) for long runs.
enum EpisodeLayoutChoice: String, CaseIterable {
    case row
    case list
    case grid
}

/// Where an episode stands: out yet (openable a week before its date, #143), how far along, watched.
struct EpisodeState {
    let unreleased: Bool
    let soon: Bool
    let fraction: Double
    let releaseDate: Date?
    let watchedAt: Double

    var watched: Bool { fraction >= watchedAt }
    var inProgress: Bool { fraction > 0 && !watched }

    init(_ ep: Episode, progress: Resume?) {
        let date = ep.released.flatMap(EpisodeState.parse)
        releaseDate = date
        watchedAt = PolarWatched.threshold
        let now = Date()
        if let date {
            unreleased = date.timeIntervalSince(now) > 7 * 86_400
            soon = !unreleased && date > now
        } else {
            unreleased = false
            soon = false
        }
        if let progress, progress.duration > 0 {
            fraction = min(1, max(0, progress.position / progress.duration))
        } else {
            fraction = 0
        }
    }

    private static func parse(_ raw: String) -> Date? {
        let iso = ISO8601DateFormatter()
        iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = iso.date(from: raw) { return d }
        iso.formatOptions = [.withInternetDateTime]
        if let d = iso.date(from: raw) { return d }
        let day = DateFormatter()
        day.locale = Locale(identifier: "en_US_POSIX")
        day.dateFormat = "yyyy-MM-dd"
        return day.date(from: String(raw.prefix(10)))
    }

    static let shortDate: DateFormatter = {
        let f = DateFormatter()
        f.setLocalizedDateFormatFromTemplate("MMM d")
        return f
    }()

    static let fullDate: DateFormatter = {
        let f = DateFormatter()
        f.setLocalizedDateFormatFromTemplate("d MMM yyyy")
        return f
    }()
}

/// The episode-rating colour scale (`--rating-*` in tokens.css, steps in lib/library/episodeRatings.ts).
enum RatingScale {
    static let steps: [(min: Double, label: String, color: Color)] = [
        (0, "Bad", Color(hex: 0x6C3FA3)),
        (5, "Poor", Color(hex: 0xD9443A)),
        (6, "Mixed", Color(hex: 0xF0961C)),
        (7, "Good", Color(hex: 0xF2CF3C)),
        (8, "Great", Color(hex: 0x2BB05B)),
        (9, "Excellent", Color(hex: 0x18703F)),
        (9.7, "Masterpiece", Color(hex: 0x1E9BF0)),
    ]

    static func step(_ rating: Double) -> Int {
        var at = 0
        for (i, s) in steps.enumerated() where rating >= s.min { at = i }
        return at
    }

    static func fill(_ rating: Double) -> Color { steps[step(rating)].color }

    /// Mixed and Good are light fills: dark text on them.
    static func ink(_ rating: Double) -> Color {
        let s = step(rating)
        return s == 2 || s == 3 ? Color(white: 0.09) : .white
    }

    static func format(_ rating: Double) -> String { String(format: "%.1f", (rating * 10).rounded() / 10) }
}

extension Color {
    init(hex: UInt32) {
        self.init(
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255
        )
    }
}

/// A season's episodes in the title sheet (`TitleBody.tsx` Episodes / `AnimeTitle.tsx` AnimeEpisodes): the
/// season chooser, the layout switch, a long season's range and recap/filler tools, then the episodes.
struct TitleEpisodesSection: View {
    let card: Card
    let seasons: [UInt32]
    @Binding var selectedSeason: UInt32
    let episodes: [Episode]
    let progress: [String: Resume]
    let flags: EpisodeFlagSet
    /// IMDb's rating per `season:episode`.
    let ratings: [String: Double]
    let runtime: String?
    let upNextId: String?
    let isAnime: Bool
    /// Every episode of the show, for the search.
    var allEpisodes: [Episode] = []
    /// Opens Episode Ratings, when the show has enough rated to chart.
    var onShowRatings: (() -> Void)? = nil
    @Bindable var model: AppModel
    let onPlay: (Episode) -> Void

    @State private var searching = false
    @State private var query = ""
    @FocusState private var searchFocused: Bool
    @AppStorage("polar.animeHideRecaps") private var hideRecaps = false
    @State private var page: Int?
    /// The side the season (or range) just chosen comes in from.
    @State private var swapEdge: Edge = .trailing
    @Namespace private var layoutPill
    @Environment(\.motionReduced) private var reduceMotion

    /// Episodes a range shows at a time; a long season (One Piece) picks its range.
    private static let pageSize = 100

    private var allowGrid: Bool { isAnime || episodes.count > 40 }

    private var layout: EpisodeLayoutChoice {
        // Settings → Browsing → Episode Layout, which the switch here also sets.
        let chosen = EpisodeLayoutChoice(rawValue: model.settings.episodeLayout) ?? .row
        return chosen == .grid && !allowGrid ? .row : chosen
    }

    private var shelf: [Episode] {
        guard hideRecaps, !flags.filler.isEmpty || !flags.recap.isEmpty else { return episodes }
        return episodes.filter { !flags.recap.contains($0.episode) }
    }

    private var pages: Int { max(1, Int(ceil(Double(shelf.count) / Double(Self.pageSize)))) }

    private var currentPage: Int {
        if let page { return min(page, pages - 1) }
        let at = shelf.firstIndex { $0.id == upNextId } ?? 0
        return min(pages - 1, at / Self.pageSize)
    }

    /// Episodes the search finds across the show: by number, name or story.
    private var found: [Episode] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        guard !q.isEmpty else { return [] }
        let pool = allEpisodes.isEmpty ? episodes : allEpisodes
        return pool.filter { ep in
            String(ep.episode) == q || "s\(ep.season)e\(ep.episode)" == q.replacingOccurrences(of: " ", with: "")
                || ep.title.lowercased().contains(q) || (ep.overview?.lowercased().contains(q) ?? false)
        }
    }

    private var visible: [Episode] {
        if searching && !query.trimmingCharacters(in: .whitespaces).isEmpty { return found }
        guard pages > 1 else { return shelf }
        let start = currentPage * Self.pageSize
        return Array(shelf[start..<min(shelf.count, start + Self.pageSize)])
    }

    private func rangeLabel(_ i: Int) -> String {
        let start = i * Self.pageSize
        let end = min(shelf.count, start + Self.pageSize) - 1
        guard start < shelf.count, end >= start else { return "" }
        return "Episodes \(shelf[start].episode)–\(shelf[end].episode)"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            // The season (or the search), and on the right one control for the season's tools: Episode Ratings,
            // search, and the layouts. "Ratings" is spelled out when the row has room for it.
            ViewThatFits(in: .horizontal) {
                headerRow(ratingsLabel: true)
                headerRow(ratingsLabel: false)
            }
            .animation(.spring(duration: 0.35, bounce: 0), value: searching)

            if pages > 1 || !flags.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        if pages > 1 {
                            Menu {
                                ForEach(0..<pages, id: \.self) { i in
                                    Button {
                                        swapEdge = i >= currentPage ? .trailing : .leading
                                        withAnimation(PolarMotion.snappy) { page = i }
                                    } label: {
                                        if i == currentPage {
                                            Label(rangeLabel(i), systemImage: "checkmark")
                                        } else {
                                            Text(rangeLabel(i))
                                        }
                                    }
                                }
                            } label: {
                                toolChip(rangeLabel(currentPage), chevron: true, on: false)
                            }
                        }
                        if !flags.isEmpty {
                            Button {
                                withAnimation(PolarMotion.snappy) { hideRecaps.toggle() }
                            } label: {
                                toolChip(hideRecaps ? "Recaps hidden" : "Hide recaps", chevron: false, on: hideRecaps)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }

            if searching && !query.trimmingCharacters(in: .whitespaces).isEmpty && visible.isEmpty {
                Text("No episodes match “\(query)”.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(.white.opacity(0.5))
                    .padding(.vertical, 20)
            } else if visible.isEmpty {
                Text("No episodes to play yet.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(.white.opacity(0.5))
                    .padding(.vertical, 20)
            } else {
                ZStack(alignment: .topLeading) {
                    episodesBody
                        .id("\(selectedSeason):\(currentPage):\(layout.rawValue)")
                        .transition(.polarSwap(from: swapEdge, reduced: reduceMotion))
                }
                .frame(maxWidth: .infinity, alignment: .topLeading)
            }
        }
        .onChange(of: selectedSeason) { _, _ in page = nil }
        .sensoryFeedback(.selection, trigger: selectedSeason)
    }

    @ViewBuilder
    private var episodesBody: some View {
        switch layout {
        case .row:
            EpisodeStrip(
                card: card, episodes: visible, progress: progress, flags: flags, ratings: ratings,
                runtime: runtime, upNextId: upNextId, model: model, onPlay: onPlay
            )
            .id("\(selectedSeason):\(currentPage)")
        case .list:
            LazyVStack(alignment: .leading, spacing: 18) {
                ForEach(visible, id: \.id) { ep in
                    EpisodeListRow(
                        card: card, episode: ep, progress: progress[ep.id], flags: flags,
                        rating: ratings["\(ep.season):\(ep.episode)"], runtime: runtime, model: model, onPlay: onPlay
                    )
                }
            }
        case .grid:
            EpisodeNumberGrid(
                episodes: visible, totalCount: shelf.count, progress: progress, flags: flags,
                ratings: ratings, upNextId: upNextId, onPlay: onPlay
            )
        }
    }

    @ViewBuilder
    private var seasonChooser: some View {
        let name: (UInt32) -> String = { $0 == 0 ? "Specials" : "Season \($0)" }
        if seasons.count > 1 {
            Menu {
                ForEach(seasons, id: \.self) { season in
                    Button {
                        guard season != selectedSeason else { return }
                        swapEdge = season > selectedSeason ? .trailing : .leading
                        withAnimation(PolarMotion.snappy) { selectedSeason = season }
                    } label: {
                        if season == selectedSeason {
                            Label(name(season), systemImage: "checkmark")
                        } else {
                            Text(name(season))
                        }
                    }
                }
            } label: {
                HStack(spacing: 7) {
                    Text(name(selectedSeason))
                        .font(.polar(16, weight: .semibold))
                    Image(systemName: "chevron.down")
                        .font(.polar(12, weight: .bold))
                }
                .foregroundStyle(.white)
                .padding(.horizontal, 16)
                .frame(height: 40)
                .background(Color.white.opacity(0.14), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        } else {
            Text(seasons.first.map(name) ?? "Episodes")
                .font(.polar(16, weight: .semibold))
                .foregroundStyle(.white.opacity(0.9))
        }
    }

    private func headerRow(ratingsLabel: Bool) -> some View {
        HStack(spacing: 10) {
            if searching {
                searchField
                    .transition(.move(edge: .leading).combined(with: .opacity))
            } else {
                seasonChooser
                    .fixedSize()
                    .transition(.opacity)
            }
            Spacer(minLength: 8)
            layoutSwitch(ratingsLabel: ratingsLabel)
                .fixedSize()
        }
    }

    private func layoutSwitch(ratingsLabel: Bool) -> some View {
        let options: [EpisodeLayoutChoice] = allowGrid ? [.row, .list, .grid] : [.row, .list]
        return HStack(spacing: 2) {
            if let onShowRatings {
                Button(action: onShowRatings) {
                    HStack(spacing: 6) {
                        RatingsGlyph()
                        if ratingsLabel {
                            Text("Ratings").font(.polar(14, weight: .semibold))
                        }
                    }
                    .foregroundStyle(.white)
                    .padding(.horizontal, ratingsLabel ? 10 : 0)
                    .frame(minWidth: 36)
                    .frame(height: 30)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Episode ratings")
                Rectangle().fill(Color.white.opacity(0.18)).frame(width: 1, height: 18).padding(.horizontal, 2)
            }
            Button {
                withAnimation(.spring(duration: 0.35, bounce: 0)) {
                    searching.toggle()
                    if !searching { query = "" }
                }
                searchFocused = searching
            } label: {
                Image(systemName: searching ? "xmark" : "magnifyingglass")
                    .font(.polar(14, weight: .semibold))
                    .foregroundStyle(.white.opacity(searching ? 1 : 0.75))
                    .frame(width: 36, height: 30)
                    .contentTransition(.symbolEffect(.replace))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(searching ? "Close episode search" : "Search episodes")
            Rectangle().fill(Color.white.opacity(0.18)).frame(width: 1, height: 18).padding(.horizontal, 2)
            ForEach(options, id: \.self) { choice in
                Button {
                    guard model.settings.episodeLayout != choice.rawValue else { return }
                    var next = model.settings
                    next.episodeLayout = choice.rawValue
                    swapEdge = PolarMotion.edge(from: layout, to: choice, in: options)
                    withAnimation(PolarMotion.snappy) { model.saveSettings(next) }
                } label: {
                    LayoutGlyph(choice: choice)
                        .opacity(layout == choice ? 1 : 0.42)
                        .frame(width: 36, height: 30)
                        .background {
                            // The highlight slides to the layout chosen.
                            if layout == choice {
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .fill(Color.white.opacity(0.16))
                                    .matchedGeometryEffect(id: "layout", in: layoutPill)
                            }
                        }
                }
                .buttonStyle(.plain)
                .sensoryFeedback(.selection, trigger: layout == choice) { _, now in now }
                .accessibilityLabel(choice == .row ? "Side by side" : choice == .list ? "Listed" : "Compact grid")
                .accessibilityAddTraits(layout == choice ? .isSelected : [])
            }
        }
        .padding(3)
        .background(Color.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
    }

    private var searchField: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").font(.polar(13, weight: .semibold)).foregroundStyle(.white.opacity(0.5))
            TextField("Search episodes", text: $query)
                .textFieldStyle(.plain)
                .font(.polar(15))
                .foregroundStyle(.white)
                .focused($searchFocused)
                .submitLabel(.search)
                .autocorrectionDisabled()
        }
        .padding(.horizontal, 12)
        .frame(height: 40)
        .background(Color.white.opacity(0.12), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }

    private func toolChip(_ label: String, chevron: Bool, on: Bool) -> some View {
        HStack(spacing: 6) {
            Text(label)
            if chevron {
                Image(systemName: "chevron.down").font(.polar(10, weight: .bold))
            }
        }
        .font(.polar(13, weight: .semibold))
        .foregroundStyle(.white)
        .padding(.horizontal, 12)
        .frame(height: 32)
        .background(on ? Color.white.opacity(0.24) : Color.white.opacity(0.1), in: Capsule())
        .overlay(Capsule().strokeBorder(Color.white.opacity(on ? 0.5 : 0.14), lineWidth: 0.75))
    }
}

/// The layout switch's glyphs, drawn as the web's SVGs are.
private struct LayoutGlyph: View {
    let choice: EpisodeLayoutChoice

    var body: some View {
        Canvas { ctx, size in
            let u = size.width / 20
            func box(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: CGFloat, _ o: Double) {
                ctx.fill(
                    Path(roundedRect: CGRect(x: x * u, y: y * u, width: w * u, height: h * u), cornerRadius: r * u),
                    with: .color(.white.opacity(o))
                )
            }
            switch choice {
            case .row:
                box(2, 5, 7, 10, 2, 1)
                box(11, 5, 7, 10, 2, 0.55)
            case .list:
                box(2, 3.5, 16, 5.5, 1.8, 1)
                box(2, 11, 16, 5.5, 1.8, 0.55)
            case .grid:
                let o: [Double] = [1, 0.7, 0.45, 0.7, 1, 0.7, 0.45, 0.7, 1]
                for r in 0..<3 {
                    for c in 0..<3 {
                        box(2.5 + CGFloat(c) * 5.4, 2.5 + CGFloat(r) * 5.4, 4.2, 4.2, 1.2, o[r * 3 + c])
                    }
                }
            }
        }
        .frame(width: 18, height: 18)
    }
}

/// Filler and Recap, as small outlined marks after the episode's name.
struct EpisodeBadges: View {
    let filler: Bool
    let recap: Bool

    var body: some View {
        HStack(spacing: 4) {
            if filler { mark("Filler", color: Color(hex: 0xF0961C)) }
            if recap { mark("Recap", color: Color(hex: 0xF2CF3C)) }
        }
    }

    private func mark(_ text: String, color: Color) -> some View {
        Text(text.uppercased())
            .font(.polar(9, weight: .bold))
            .tracking(0.4)
            .foregroundStyle(color)
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .overlay(RoundedRectangle(cornerRadius: 3, style: .continuous).strokeBorder(color.opacity(0.7), lineWidth: 0.8))
    }
}

/// IMDb's rating for an episode: a star and the number, coloured on the ratings scale.
struct EpisodeRatingTag: View {
    let rating: Double

    var body: some View {
        HStack(spacing: 2) {
            Image(systemName: "star.fill").font(.polar(8, weight: .bold))
            Text(RatingScale.format(rating)).font(.polar(11, weight: .bold).monospacedDigit())
        }
        .foregroundStyle(RatingScale.ink(rating))
        .padding(.horizontal, 5)
        .padding(.vertical, 2)
        .background(RatingScale.fill(rating), in: RoundedRectangle(cornerRadius: 4, style: .continuous))
        .accessibilityLabel("IMDb \(RatingScale.format(rating))")
    }
}

/// The still with its play ring and progress, shared by the list and the strip.
private struct EpisodeStill: View {
    let url: String?
    let fallback: String?
    let width: CGFloat
    let height: CGFloat
    let state: EpisodeState
    let ring: CGFloat
    @Environment(\.polarSpoilers) private var spoilers

    var body: some View {
        ZStack {
            PolarImage(url: url ?? fallback, maxPixelSize: Int(width * 2.4))
                .frame(width: width, height: height)
                .blur(radius: spoilers.blurStills && !state.watched ? 22 : 0)
                .brightness(spoilers.blurStills && !state.watched ? -0.3 : 0)
                .scaleEffect(spoilers.blurStills && !state.watched ? 1.15 : 1)
                .frame(width: width, height: height)
                .clipped()

            if state.unreleased {
                Text(state.releaseDate.map { EpisodeState.shortDate.string(from: $0) } ?? "Soon")
                    .font(.polar(12, weight: .bold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(.black.opacity(0.6), in: Capsule())
            } else {
                Circle()
                    .fill(Color.black.opacity(0.42))
                    .frame(width: ring, height: ring)
                    .overlay(
                        Image(systemName: "play.fill")
                            .font(.polar(ring * 0.38))
                            .foregroundStyle(.white)
                            .offset(x: ring * 0.04)
                    )
                    .overlay(Circle().strokeBorder(Color.white.opacity(0.85), lineWidth: 1.3))
            }

            if state.fraction > 0 {
                VStack {
                    Spacer()
                    GeometryReader { geo in
                        ZStack(alignment: .leading) {
                            Rectangle().fill(Color.white.opacity(0.28))
                            Rectangle()
                                .fill(PolarColors.accent)
                                .frame(width: geo.size.width * max(state.fraction, 0.03))
                        }
                    }
                    .frame(height: 3)
                }
            }
        }
        .frame(width: width, height: height)
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
    }
}

func episodeMeta(_ ep: Episode, state: EpisodeState, progress: Resume?, runtime: String?) -> String {
    if state.unreleased {
        return state.releaseDate.map { "Coming \(EpisodeState.shortDate.string(from: $0))" } ?? "Not yet released"
    }
    if state.soon, let d = state.releaseDate {
        return "Airs \(EpisodeState.shortDate.string(from: d))"
    }
    if state.inProgress, let progress {
        let left = max(0, Int((progress.duration - progress.position) / 60))
        return "\(left)m left"
    }
    return runtime ?? ""
}

struct EpisodeListRow: View {
    @Environment(\.polarSpoilers) private var spoilers
    let card: Card
    let episode: Episode
    let progress: Resume?
    let flags: EpisodeFlagSet
    let rating: Double?
    let runtime: String?
    @Bindable var model: AppModel
    let onPlay: (Episode) -> Void

    var body: some View {
        let ep = episode
        let state = EpisodeState(ep, progress: progress)
        let offline = model.downloadForVideo(ep.id)
        VStack(alignment: .leading, spacing: 9) {
            HStack(spacing: 12) {
                Button {
                    onPlay(ep)
                } label: {
                    EpisodeStill(url: ep.thumbnail, fallback: card.background, width: 132, height: 74, state: state, ring: 34)
                }
                .buttonStyle(.plain)
                .disabled(state.unreleased)
                .accessibilityLabel("Play episode \(ep.episode)")

                VStack(alignment: .leading, spacing: 4) {
                    Text("\(ep.episode). \(ep.title.isEmpty ? "Episode \(ep.episode)" : ep.title)")
                        .font(.polar(15, weight: .bold))
                        .foregroundStyle(.white)
                        .lineLimit(2)
                    HStack(spacing: 6) {
                        let meta = episodeMeta(ep, state: state, progress: progress, runtime: runtime)
                        if !meta.isEmpty {
                            Text(meta)
                                .font(.polar(.caption))
                                .foregroundStyle(.white.opacity(0.55))
                        }
                        if let rating { EpisodeRatingTag(rating: rating) }
                        EpisodeBadges(filler: flags.filler.contains(ep.episode), recap: flags.recap.contains(ep.episode))
                    }
                }

                Spacer(minLength: 4)

                if !state.unreleased {
                    Image(systemName: offline?.state == .done ? "arrow.down.circle.fill" : "arrow.down.to.line")
                        .font(.polar(19, weight: .medium))
                        .foregroundStyle(offline?.state == .done ? Color.green : .white.opacity(0.8))
                        .accessibilityLabel(offline?.state == .done ? "Downloaded" : "Download")
                }
            }

            if let overview = ep.overview, !overview.isEmpty, !(spoilers.hideOverviews && !state.watched) {
                Text(overview)
                    .font(.polar(13))
                    .lineSpacing(2)
                    .foregroundStyle(.white.opacity(0.62))
                    .lineLimit(3)
            }
        }
        .contentShape(Rectangle())
    }
}

/// A season side by side (Polarity's own layout), opening on the episode you're up to.
struct EpisodeStrip: View {
    @Environment(\.polarSpoilers) private var spoilers
    let card: Card
    let episodes: [Episode]
    let progress: [String: Resume]
    let flags: EpisodeFlagSet
    let ratings: [String: Double]
    let runtime: String?
    let upNextId: String?
    @Bindable var model: AppModel
    let onPlay: (Episode) -> Void

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 12) {
                    ForEach(episodes, id: \.id) { ep in
                        card(ep).id(ep.id)
                    }
                }
                .scrollTargetLayout()
            }
            .scrollTargetBehavior(.viewAligned)
            .onAppear {
                if let upNextId, episodes.contains(where: { $0.id == upNextId }) {
                    proxy.scrollTo(upNextId, anchor: .leading)
                }
            }
        }
    }

    private func card(_ ep: Episode) -> some View {
        let p = progress[ep.id]
        let state = EpisodeState(ep, progress: p)
        let rating = ratings["\(ep.season):\(ep.episode)"]
        let offline = model.downloadForVideo(ep.id)
        let meta = [
            episodeMeta(ep, state: state, progress: p, runtime: runtime),
            !state.unreleased && !state.soon ? state.releaseDate.map { EpisodeState.fullDate.string(from: $0) } : nil,
        ].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
        return VStack(alignment: .leading, spacing: 7) {
            Button {
                onPlay(ep)
            } label: {
                EpisodeStill(url: ep.thumbnail, fallback: card.background, width: 230, height: 129, state: state, ring: 40)
            }
            .buttonStyle(.plain)
            .disabled(state.unreleased)

            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text("\(ep.episode)")
                    .font(.polar(15, weight: .heavy).monospacedDigit())
                    .foregroundStyle(.white.opacity(0.5))
                Text(ep.title.isEmpty ? "Episode \(ep.episode)" : ep.title)
                    .font(.polar(15, weight: .bold))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Spacer(minLength: 2)
                if !state.unreleased {
                    Image(systemName: offline?.state == .done ? "arrow.down.circle.fill" : "arrow.down.to.line")
                        .font(.polar(16, weight: .medium))
                        .foregroundStyle(offline?.state == .done ? Color.green : .white.opacity(0.75))
                }
            }
            HStack(spacing: 6) {
                if !meta.isEmpty {
                    Text(meta).font(.polar(.caption)).foregroundStyle(.white.opacity(0.55)).lineLimit(1)
                }
                if let rating { EpisodeRatingTag(rating: rating) }
                EpisodeBadges(filler: flags.filler.contains(ep.episode), recap: flags.recap.contains(ep.episode))
            }
            if let overview = ep.overview, !overview.isEmpty, !(spoilers.hideOverviews && !state.watched) {
                Text(overview)
                    .font(.polar(13))
                    .foregroundStyle(.white.opacity(0.6))
                    .lineLimit(3)
                    .multilineTextAlignment(.leading)
            }
        }
        .frame(width: 230, alignment: .leading)
    }
}

/// The compact numbered grid for long runs (desk/EpisodeGrid.tsx): a tile per episode, coloured by where it
/// stands, with what's watched, the fillers and the order to hand. A long press previews the episode.
struct EpisodeNumberGrid: View {
    let episodes: [Episode]
    let totalCount: Int
    let progress: [String: Resume]
    let flags: EpisodeFlagSet
    let ratings: [String: Double]
    let upNextId: String?
    let onPlay: (Episode) -> Void

    @State private var reversed = false
    @State private var hideFiller = false
    @State private var hideWatched = false

    var body: some View {
        let states = Dictionary(uniqueKeysWithValues: episodes.map { ($0.id, EpisodeState($0, progress: progress[$0.id])) })
        let watched = episodes.filter { states[$0.id]?.watched == true }.count
        let fillerCount = episodes.filter { flags.filler.contains($0.episode) }.count
        let recapCount = episodes.filter { flags.recap.contains($0.episode) }.count
        let upcoming = episodes.filter { states[$0.id]?.unreleased == true }.count
        var shown = episodes
        if hideFiller { shown = shown.filter { !flags.filler.contains($0.episode) } }
        if hideWatched { shown = shown.filter { states[$0.id]?.watched != true } }
        if reversed { shown.reverse() }

        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                if watched > 0 {
                    Text("\(watched) / \(totalCount) watched")
                        .font(.polar(13, weight: .semibold).monospacedDigit())
                        .foregroundStyle(.white.opacity(0.85))
                    GeometryReader { geo in
                        ZStack(alignment: .leading) {
                            Capsule().fill(Color.white.opacity(0.16))
                            Capsule().fill(PolarColors.accent)
                                .frame(width: geo.size.width * Double(watched) / Double(max(totalCount, 1)))
                        }
                    }
                    .frame(width: 70, height: 4)
                } else {
                    Text("\(totalCount) episodes")
                        .font(.polar(13, weight: .semibold).monospacedDigit())
                        .foregroundStyle(.white.opacity(0.85))
                }
                Spacer(minLength: 4)
            }

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    if fillerCount > 0 {
                        toggle(hideFiller ? "Filler hidden" : "Hide filler", icon: nil, dot: Color(hex: 0xF0961C), on: hideFiller) { hideFiller.toggle() }
                    }
                    if watched > 0 {
                        toggle(hideWatched ? "Unwatched" : "Hide watched", icon: hideWatched ? "eye.slash" : "eye", dot: nil, on: hideWatched) { hideWatched.toggle() }
                    }
                    toggle(reversed ? "Newest first" : "Oldest first", icon: "arrow.up.arrow.down", dot: nil, on: reversed) { reversed.toggle() }
                }
            }

            if shown.isEmpty {
                Text("No episodes match these filters.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(.white.opacity(0.5))
                    .padding(.vertical, 16)
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 50, maximum: 64), spacing: 7)], spacing: 7) {
                    ForEach(shown, id: \.id) { ep in
                        tile(ep, state: states[ep.id]!)
                    }
                }
            }

            legend(upNext: upNextId.map { id in episodes.contains { $0.id == id } } ?? false, watched: watched > 0, filler: fillerCount, recap: recapCount, upcoming: upcoming > 0)
        }
        .animation(.easeOut(duration: 0.2), value: hideFiller)
        .animation(.easeOut(duration: 0.2), value: hideWatched)
        .animation(.easeOut(duration: 0.2), value: reversed)
    }

    private func tile(_ ep: Episode, state: EpisodeState) -> some View {
        let isUpNext = ep.id == upNextId
        let filler = flags.filler.contains(ep.episode)
        let recap = flags.recap.contains(ep.episode)
        let fill: Color = isUpNext ? PolarColors.accent : state.watched ? Color.white.opacity(0.06) : Color.white.opacity(0.12)
        return Button {
            onPlay(ep)
        } label: {
            ZStack {
                RoundedRectangle(cornerRadius: 8, style: .continuous).fill(fill)
                if state.unreleased {
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(Color.white.opacity(0.25), style: StrokeStyle(lineWidth: 1, dash: [3, 3]))
                }
                Text("\(ep.episode)")
                    .font(.polar(15, weight: .bold).monospacedDigit())
                    .foregroundStyle(state.watched && !isUpNext ? Color.white.opacity(0.42) : .white)
                    .minimumScaleFactor(0.6)
                if state.watched && !isUpNext {
                    Image(systemName: "checkmark")
                        .font(.polar(8, weight: .heavy))
                        .foregroundStyle(.white.opacity(0.55))
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
                        .padding(4)
                }
                if filler || recap {
                    Circle()
                        .fill(filler ? Color(hex: 0xF0961C) : Color(hex: 0xF2CF3C))
                        .frame(width: 6, height: 6)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        .padding(5)
                }
                if state.inProgress {
                    GeometryReader { geo in
                        Capsule().fill(isUpNext ? Color.white : PolarColors.accent)
                            .frame(width: max(4, (geo.size.width - 10) * state.fraction), height: 2.5)
                            .position(x: 5 + max(4, (geo.size.width - 10) * state.fraction) / 2, y: geo.size.height - 5)
                    }
                }
            }
            .frame(height: 46)
            .opacity(state.unreleased ? 0.5 : 1)
        }
        .buttonStyle(PosterPressStyle())
        .disabled(state.unreleased)
        .contextMenu {
            Button {
                onPlay(ep)
            } label: {
                Label("Play Episode \(ep.episode)", systemImage: "play.fill")
            }
        } preview: {
            EpisodeTilePreview(episode: ep, state: state, rating: ratings["\(ep.season):\(ep.episode)"], filler: filler, recap: recap)
        }
        .accessibilityLabel(
            ["Episode \(ep.episode)", ep.title, filler ? "Filler" : "", recap ? "Recap" : "", state.watched ? "Watched" : "", state.unreleased ? "Upcoming" : ""]
                .filter { !$0.isEmpty }.joined(separator: ", ")
        )
    }

    private func toggle(_ label: String, icon: String?, dot: Color?, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                if let dot { Circle().fill(dot).frame(width: 7, height: 7) }
                if let icon { Image(systemName: icon).font(.polar(11, weight: .semibold)) }
                Text(label)
            }
            .font(.polar(12.5, weight: .semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 11)
            .frame(height: 30)
            .background(on ? Color.white.opacity(0.24) : Color.white.opacity(0.09), in: Capsule())
            .overlay(Capsule().strokeBorder(Color.white.opacity(on ? 0.45 : 0.12), lineWidth: 0.75))
        }
        .buttonStyle(.plain)
    }

    private func legend(upNext: Bool, watched: Bool, filler: Int, recap: Int, upcoming: Bool) -> some View {
        let keys: [(String, Color, Bool)] = [
            ("Up next", PolarColors.accent, upNext),
            ("Watched", Color.white.opacity(0.12), watched),
            ("Filler (\(filler))", Color(hex: 0xF0961C), filler > 0),
            ("Recap (\(recap))", Color(hex: 0xF2CF3C), recap > 0),
            ("Upcoming", Color.white.opacity(0.3), upcoming),
        ]
        return HStack(spacing: 12) {
            ForEach(keys.filter(\.2), id: \.0) { label, color, _ in
                HStack(spacing: 5) {
                    RoundedRectangle(cornerRadius: 2.5).fill(color).frame(width: 10, height: 10)
                    Text(label).font(.polar(11, weight: .medium)).foregroundStyle(.white.opacity(0.6))
                }
            }
        }
        .accessibilityHidden(true)
    }
}

/// What a long press on a grid tile shows: the episode's still, name and story.
private struct EpisodeTilePreview: View {
    let episode: Episode
    let state: EpisodeState
    let rating: Double?
    let filler: Bool
    let recap: Bool
    @Environment(\.polarSpoilers) private var spoilers

    var body: some View {
        let hidden = !state.watched
        VStack(alignment: .leading, spacing: 8) {
            PolarImage(url: episode.thumbnail, maxPixelSize: 640)
                .frame(width: 300, height: 169)
                .blur(radius: spoilers.blurStills && hidden ? 22 : 0)
                .brightness(spoilers.blurStills && hidden ? -0.3 : 0)
                .scaleEffect(spoilers.blurStills && hidden ? 1.15 : 1)
                .frame(width: 300, height: 169)
                .clipped()
            VStack(alignment: .leading, spacing: 6) {
                Text("\(episode.episode). \(episode.title.isEmpty ? "Episode \(episode.episode)" : episode.title)")
                    .font(.polar(.headline))
                    .foregroundStyle(.white)
                HStack(spacing: 6) {
                    if let d = state.releaseDate {
                        Text(EpisodeState.fullDate.string(from: d)).font(.polar(.caption)).foregroundStyle(.white.opacity(0.6))
                    }
                    if let rating { EpisodeRatingTag(rating: rating) }
                    EpisodeBadges(filler: filler, recap: recap)
                }
                if let overview = episode.overview, !overview.isEmpty, !(spoilers.hideOverviews && hidden) {
                    Text(overview).font(.polar(.footnote)).foregroundStyle(.white.opacity(0.7)).lineLimit(5)
                }
            }
            .padding(.horizontal, 12)
            .padding(.bottom, 12)
        }
        .frame(width: 300)
        .background(Color(white: 0.1))
        .environment(\.colorScheme, .dark)
    }
}

/// The Episode ratings pill's glyph: a 3×3 of squares in the scale's colours.
private struct RatingsGlyph: View {
    var body: some View {
        Canvas { ctx, size in
            let u = size.width / 3
            let steps = [4, 3, 5, 3, 4, 2, 5, 4, 3]
            for r in 0..<3 {
                for c in 0..<3 {
                    let rect = CGRect(x: CGFloat(c) * u + 0.6, y: CGFloat(r) * u + 0.6, width: u - 1.2, height: u - 1.2)
                    ctx.fill(Path(roundedRect: rect, cornerRadius: 1.2), with: .color(RatingScale.steps[steps[r * 3 + c]].color))
                }
            }
        }
        .frame(width: 14, height: 14)
        .accessibilityHidden(true)
    }
}
