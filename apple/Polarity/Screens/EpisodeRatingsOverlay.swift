import Charts
import PolarKit
import SwiftUI

/// A show's episode ratings, arranged for the views (`ratingGrid` in lib/library/episodeRatings.ts): a row per
/// season, a cell per episode with its IMDb rating (when rated) and step on the colour scale, and the season's
/// average (rounded to one decimal before colouring, matching `tenth` in `episodeRatings.ts`).
struct RatingGridModel {
    struct Cell: Identifiable {
        let episode: Episode
        let rating: Double?
        let votes: UInt64?
        let released: Bool
        var id: String { episode.id }
        var step: Int? { rating.map(RatingScale.step) }
    }

    struct Row: Identifiable {
        let season: UInt32
        let cells: [Cell]
        var id: UInt32 { season }
        var average: Double? {
            let rated = cells.compactMap(\.rating)
            guard !rated.isEmpty else { return nil }
            let raw = rated.reduce(0, +) / Double(rated.count)
            return (raw * 10).rounded() / 10
        }
    }

    let rows: [Row]
    var columns: Int { rows.map(\.cells.count).max() ?? 0 }

    init(episodes: [Episode], ratings: [String: EpisodeRatingInfo]) {
        let regular = episodes.filter { $0.season > 0 }
        let bySeason = Dictionary(grouping: regular, by: \.season)
        rows = bySeason.keys.sorted().map { season in
            Row(season: season, cells: (bySeason[season] ?? []).sorted { $0.episode < $1.episode }.map { ep in
                let r = ratings["\(ep.season):\(ep.episode)"]
                return Cell(episode: ep, rating: r?.rating, votes: r?.votes, released: !EpisodeState(ep, progress: nil).unreleased)
            })
        }
    }

    /// Too few rated to say anything: no chart (`showRatingGrid`: at least 6, and half of those out).
    var worthShowing: Bool {
        let released = rows.flatMap(\.cells).filter(\.released)
        let rated = released.filter { $0.rating != nil }.count
        return rated >= 6 && Double(rated) >= Double(released.count) * 0.5
    }

    var ratedCells: [Cell] {
        rows.flatMap(\.cells).filter { $0.released && $0.rating != nil }
    }

    var overallAverage: Double? {
        let scores = ratedCells.compactMap(\.rating)
        guard !scores.isEmpty else { return nil }
        let raw = scores.reduce(0, +) / Double(scores.count)
        return (raw * 10).rounded() / 10
    }

    var highestRatedCell: Cell? {
        ratedCells.max { a, b in
            let ra = a.rating ?? 0
            let rb = b.rating ?? 0
            if ra != rb { return ra < rb }
            return (a.votes ?? 0) < (b.votes ?? 0)
        }
    }
}

/// Episode Ratings (desk/RatingsOverlay.tsx + components/title/EpisodeRatingsViews.tsx): a full-screen frosted
/// overlay adapting cleanly to Light & Dark mode, with Grid, Wrapped, Timeline, and Episode List views, shared
/// legend, and floating close button in the bottom safe area. Any episode opens through `onOpen`.
struct EpisodeRatingsOverlay: View {
    enum ChartView: String, CaseIterable, Identifiable {
        case grid = "Grid"
        case wrapped = "Wrapped"
        case timeline = "Timeline"
        case list = "Episode List"
        var id: String { rawValue }
    }

    let showName: String
    let grid: RatingGridModel
    /// When `true`, the presenter handles opening the episode in its `onDismiss` callback without a delay.
    var deferOpenToPresenter: Bool = false
    let onOpen: (Episode) -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme
    @AppStorage("polar.episodeRatingsView") private var storedView = ChartView.grid.rawValue
    @AppStorage("polar.episodeRatingsAxis") private var horizontal = false
    @State private var direction: Edge = .trailing
    @State private var dragY: CGFloat = 0

    private var view: ChartView { ChartView(rawValue: storedView) ?? .grid }

    private var frostedTint: Color {
        colorScheme == .light ? Color(white: 0.96).opacity(0.76) : Color.black.opacity(0.84)
    }

    private var opaqueBackdrop: Color {
        PolarColors.canvas
    }

    var body: some View {
        ZStack(alignment: .bottom) {
            Group {
                if reduceTransparency {
                    opaqueBackdrop
                } else {
                    Rectangle().fill(.ultraThinMaterial).overlay(frostedTint)
                }
            }
            .opacity(max(0.25, 1.0 - Double(dragY) / 360.0))
            .ignoresSafeArea()

            VStack(spacing: 14) {
                headerArea

                HStack(spacing: 8) {
                    Picker("Chart", selection: Binding(get: { view }, set: { next in
                        let all = ChartView.allCases
                        direction = (all.firstIndex(of: next) ?? 0) >= (all.firstIndex(of: view) ?? 0) ? .trailing : .leading
                        withAnimation(reduceMotion ? .easeOut(duration: 0.15) : .spring(duration: 0.4, bounce: 0)) {
                            storedView = next.rawValue
                        }
                    })) {
                        ForEach(ChartView.allCases) { Text($0 == .list ? "List" : $0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .frame(maxWidth: 360)

                    if view == .grid {
                        axisToggle
                            .transition(.scale(scale: 0.8).combined(with: .opacity))
                    }
                }
                .padding(.horizontal, 16)

                ZStack {
                    switch view {
                    case .grid:
                        RatingsGridView(grid: grid, horizontal: horizontal, onOpen: open)
                            .id(horizontal)
                            .transition(slide)
                    case .wrapped:
                        RatingsWrappedView(grid: grid, onOpen: open).transition(slide)
                    case .timeline:
                        RatingsTimelineView(grid: grid, onOpen: open).transition(slide)
                    case .list:
                        RatingsEpisodeList(grid: grid, onOpen: open).transition(slide)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .clipped()

                RatingsLegend()
                    .padding(.bottom, 8)
            }
            .offset(y: dragY)
            .safeAreaInset(edge: .bottom, spacing: 0) {
                Button {
                    dismiss()
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(22, weight: .semibold))
                        .foregroundStyle(PolarColors.pillInk)
                        .frame(width: 58, height: 58)
                        .background(PolarColors.pillLight, in: Circle())
                        .shadow(color: .black.opacity(colorScheme == .light ? 0.18 : 0.4), radius: 14, y: 5)
                }
                .buttonStyle(.plain)
                .padding(.top, 4)
                .padding(.bottom, 14)
                .accessibilityLabel("Close")
            }
        }
        .presentationBackground(.clear)
    }

    private var headerArea: some View {
        VStack(spacing: 8) {
            Capsule()
                .fill(PolarColors.inkTertiary.opacity(0.65))
                .frame(width: 36, height: 4)
                .padding(.top, 8)
                .accessibilityHidden(true)

            VStack(spacing: 3) {
                Text("Episode Ratings")
                    .font(.polar(22, weight: .bold))
                    .tracking(-0.3)
                    .foregroundStyle(PolarColors.ink)
                Text(showName)
                    .font(.polar(14, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineLimit(1)
            }

            if grid.overallAverage != nil || grid.highestRatedCell != nil {
                summaryStrip
            }
        }
        .frame(maxWidth: .infinity)
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 12)
                .onChanged { value in
                    guard value.translation.height > 0, abs(value.translation.height) > abs(value.translation.width) else { return }
                    dragY = value.translation.height * 0.72
                }
                .onEnded { value in
                    let dy = value.translation.height
                    let predicted = value.predictedEndTranslation.height
                    if dy > 100 || (predicted - dy > 120 && dy > 24) {
                        dismiss()
                    } else {
                        withAnimation(reduceMotion ? .easeOut(duration: 0.15) : PolarMotion.snappy) {
                            dragY = 0
                        }
                    }
                }
        )
    }

    private var summaryStrip: some View {
        HStack(spacing: 8) {
            if let avg = grid.overallAverage {
                HStack(spacing: 5) {
                    Text("Avg")
                        .font(.polar(11, weight: .semibold))
                        .foregroundStyle(PolarColors.inkSecondary)
                    SeasonAverageBadge(value: avg)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
                .background(PolarColors.fill2, in: Capsule())
            }

            if let best = grid.highestRatedCell, let score = best.rating {
                Button {
                    open(best.episode)
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "crown.fill")
                            .font(.polar(10, weight: .bold))
                            .foregroundStyle(PolarColors.imdbGold)
                        Text("Best: S\(best.episode.season)E\(best.episode.episode)")
                            .font(.polar(12, weight: .semibold).monospacedDigit())
                            .foregroundStyle(PolarColors.ink)
                        Text(RatingScale.format(score))
                            .font(.polar(11, weight: .bold).monospacedDigit())
                            .foregroundStyle(RatingScale.ink(score))
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(RatingScale.fill(score), in: Capsule())
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(PolarColors.fill2, in: Capsule())
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(PolarPressStyle())
                .accessibilityLabel("Jump to highest rated episode, Season \(best.episode.season) Episode \(best.episode.episode), rated \(RatingScale.format(score))")
            }
        }
        .padding(.horizontal, 16)
    }

    private var slide: AnyTransition {
        reduceMotion ? .opacity : .asymmetric(
            insertion: .move(edge: direction).combined(with: .opacity),
            removal: .move(edge: direction == .trailing ? .leading : .trailing).combined(with: .opacity)
        )
    }

    private func open(_ ep: Episode) {
        if deferOpenToPresenter {
            onOpen(ep)
            dismiss()
        } else {
            dismiss()
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(250))
                onOpen(ep)
            }
        }
    }

    private var axisToggle: some View {
        HStack(spacing: 2) {
            axisButton(horizontal: false, label: "Seasons as columns")
            axisButton(horizontal: true, label: "Seasons as rows")
        }
        .padding(3)
        .background(PolarColors.fill2, in: Capsule())
    }

    private func axisButton(horizontal value: Bool, label: String) -> some View {
        Button {
            withAnimation(reduceMotion ? nil : .spring(duration: 0.35, bounce: 0)) { horizontal = value }
        } label: {
            Canvas { ctx, size in
                let u = size.width / 16
                for i in 0..<3 {
                    let o = [1, 0.72, 0.45][i]
                    let r = value
                        ? CGRect(x: 2.5 * u, y: (2 + CGFloat(i) * 4.4) * u, width: 11 * u, height: 3.2 * u)
                        : CGRect(x: (2 + CGFloat(i) * 4.4) * u, y: 2.5 * u, width: 3.2 * u, height: 11 * u)
                    ctx.fill(Path(roundedRect: r, cornerRadius: u), with: .color(PolarColors.ink.opacity(o)))
                }
            }
            .frame(width: 16, height: 16)
            .opacity(horizontal == value ? 1 : 0.45)
            .frame(width: 44, height: 34)
            .background(horizontal == value ? PolarColors.fill4 : .clear, in: Capsule())
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(horizontal == value ? .isSelected : [])
    }
}

/// The scale's steps, each a swatch, name and range ("9.7+", "8–9", "under 5").
struct RatingsLegend: View {
    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 14) {
                ForEach(Array(RatingScale.steps.indices.reversed()), id: \.self) { i in
                    let s = RatingScale.steps[i]
                    let next = i + 1 < RatingScale.steps.count ? RatingScale.steps[i + 1].min : nil
                    let range = i == 0 ? "under 5" : next.map { "\(Self.num(s.min))–\(Self.num($0))" } ?? "\(Self.num(s.min))+"
                    HStack(spacing: 5) {
                        Circle().fill(s.color).frame(width: 9, height: 9)
                        Text(s.label).font(.polar(12, weight: .medium)).foregroundStyle(PolarColors.ink)
                        Text(range).font(.polar(12)).foregroundStyle(PolarColors.inkTertiary)
                    }
                }
            }
            .padding(.horizontal, 20)
        }
        .accessibilityElement(children: .combine)
    }

    private static func num(_ v: Double) -> String { v == v.rounded() ? String(Int(v)) : String(format: "%.1f", v) }
}

/// A rating cell, coloured by its step; the number is always there, so colour is never the only cue.
/// Unrated released episodes show "–"; unreleased episodes show "·" (matching `EpisodeRatings.tsx` & tests).
private struct RatingCellView: View {
    let cell: RatingGridModel.Cell
    var width: CGFloat = 46
    var height: CGFloat = 36
    let onOpen: (Episode) -> Void

    var body: some View {
        let epTitle = cell.episode.title.isEmpty ? "Episode \(cell.episode.episode)" : cell.episode.title
        let a11ySuffix = cell.released
            ? (cell.rating.map { "rated \(RatingScale.format($0))" } ?? "no rating")
            : "not out yet"

        Button {
            onOpen(cell.episode)
        } label: {
            Text(cell.released ? (cell.rating.map(RatingScale.format) ?? "–") : "·")
                .font(.polar(13, weight: .bold).monospacedDigit())
                .foregroundStyle(cell.released ? (cell.rating.map(RatingScale.ink) ?? PolarColors.inkTertiary) : PolarColors.inkTertiary.opacity(0.7))
                .frame(width: width, height: height)
                .background(
                    (cell.released ? cell.rating.map(RatingScale.fill) : nil) ?? PolarColors.fill2,
                    in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                )
        }
        .buttonStyle(PosterPressStyle())
        .disabled(!cell.released)
        .opacity(cell.released ? 1 : 0.45)
        .contextMenu {
            if cell.released {
                Button {
                    onOpen(cell.episode)
                } label: {
                    Label("Play S\(cell.episode.season) E\(cell.episode.episode)", systemImage: "play.fill")
                }
            }
        } preview: {
            VStack(alignment: .leading, spacing: 6) {
                PolarImage(url: cell.episode.thumbnail, maxPixelSize: 600).frame(width: 280, height: 158).clipped()
                Text("S\(cell.episode.season) E\(cell.episode.episode) · \(epTitle)")
                    .font(.polar(.headline)).foregroundStyle(PolarColors.ink).padding(.horizontal, 12)
                Text(cell.released ? (cell.rating.map { "★ \(RatingScale.format($0))" } ?? "No rating") : "Not out yet")
                    .font(.polar(.subheadline)).foregroundStyle(PolarColors.inkSecondary).padding(.horizontal, 12).padding(.bottom, 12)
            }
            .frame(width: 280)
            .background(PolarColors.surface)
        }
        .accessibilityLabel("Season \(cell.episode.season), episode \(cell.episode.episode), \(epTitle), \(a11ySuffix)")
    }
}

/// The Grid: a column per season and a row per episode (or, turned, a row per season), averages at the end.
private struct RatingsGridView: View {
    let grid: RatingGridModel
    let horizontal: Bool
    let onOpen: (Episode) -> Void

    var body: some View {
        GeometryReader { geo in
            ScrollView([.horizontal, .vertical], showsIndicators: false) {
                Grid(horizontalSpacing: 4, verticalSpacing: 4) {
                    if horizontal {
                        GridRow {
                            label("").frame(width: 36)
                            ForEach(0..<grid.columns, id: \.self) { c in label("E\(c + 1)").frame(width: 46) }
                            label("AVG.").frame(width: 46)
                        }
                        ForEach(grid.rows) { row in
                            GridRow {
                                label("S\(row.season)").frame(width: 36, alignment: .trailing)
                                ForEach(0..<grid.columns, id: \.self) { c in
                                    if c < row.cells.count {
                                        RatingCellView(cell: row.cells[c], onOpen: onOpen)
                                    } else {
                                        Color.clear.frame(width: 46, height: 36)
                                    }
                                }
                                average(row.average)
                            }
                        }
                    } else {
                        GridRow {
                            label("").frame(width: 36)
                            ForEach(grid.rows) { row in label("S\(row.season)").frame(width: 46) }
                        }
                        ForEach(0..<grid.columns, id: \.self) { r in
                            GridRow {
                                label("E\(r + 1)").frame(width: 36, alignment: .trailing)
                                ForEach(grid.rows) { row in
                                    if r < row.cells.count {
                                        RatingCellView(cell: row.cells[r], onOpen: onOpen)
                                    } else {
                                        Color.clear.frame(width: 46, height: 36)
                                    }
                                }
                            }
                        }
                        GridRow {
                            label("AVG.").frame(width: 36, alignment: .trailing)
                            ForEach(grid.rows) { row in average(row.average) }
                        }
                        .padding(.top, 6)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 6)
                .frame(minWidth: geo.size.width, alignment: .center)
            }
        }
    }

    private func label(_ text: String) -> some View {
        Text(text)
            .font(.polar(11, weight: .semibold).monospacedDigit())
            .foregroundStyle(PolarColors.inkSecondary)
    }

    @ViewBuilder
    private func average(_ avg: Double?) -> some View {
        if let avg {
            Text(RatingScale.format(avg))
                .font(.polar(13, weight: .heavy).monospacedDigit())
                .foregroundStyle(PolarColors.ink)
                .frame(width: 46, height: 36)
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(RatingScale.fill(avg), lineWidth: 1.6))
                .accessibilityLabel("Season average \(RatingScale.format(avg))")
        } else {
            Text("–").foregroundStyle(PolarColors.inkTertiary).frame(width: 46, height: 36)
        }
    }
}

/// Wrapped: each season's episodes as tiles that wrap, the number and title on top, the rating large beneath.
private struct RatingsWrappedView: View {
    let grid: RatingGridModel
    let onOpen: (Episode) -> Void

    var body: some View {
        ScrollView(showsIndicators: false) {
            LazyVStack(alignment: .leading, spacing: 22) {
                ForEach(grid.rows) { row in
                    let releasedCells = row.cells.filter(\.released)
                    if !releasedCells.isEmpty {
                        VStack(alignment: .leading, spacing: 10) {
                            HStack(spacing: 8) {
                                Text("Season \(row.season)")
                                    .font(.polar(17, weight: .bold))
                                    .foregroundStyle(PolarColors.ink)
                                if let avg = row.average { SeasonAverageBadge(value: avg) }
                            }
                            LazyVGrid(columns: [GridItem(.adaptive(minimum: 104), spacing: 8)], spacing: 8) {
                                ForEach(Array(releasedCells.enumerated()), id: \.element.id) { i, cell in
                                    tile(cell, index: i)
                                }
                            }
                        }
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 12)
        }
    }

    private func tile(_ cell: RatingGridModel.Cell, index: Int) -> some View {
        let ink = cell.rating.map(RatingScale.ink) ?? PolarColors.ink
        return Button {
            onOpen(cell.episode)
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 4) {
                    Text("E\(index + 1)").font(.polar(11, weight: .bold).monospacedDigit())
                    Text(cell.episode.title.isEmpty ? "Episode \(cell.episode.episode)" : cell.episode.title)
                        .font(.polar(11, weight: .medium))
                        .lineLimit(1)
                        .opacity(0.8)
                }
                Text(cell.rating.map(RatingScale.format) ?? "–")
                    .font(.polar(24, weight: .heavy).monospacedDigit())
            }
            .foregroundStyle(ink)
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(cell.rating.map(RatingScale.fill) ?? PolarColors.fill2, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .buttonStyle(PosterPressStyle())
        .accessibilityLabel("Season \(cell.episode.season), episode \(cell.episode.episode), \(cell.episode.title), \(cell.rating.map { "rated \(RatingScale.format($0))" } ?? "no rating")")
    }
}

private struct SeasonAverageBadge: View {
    let value: Double
    var body: some View {
        Text(RatingScale.format(value))
            .font(.polar(12, weight: .bold).monospacedDigit())
            .foregroundStyle(RatingScale.ink(value))
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .background(RatingScale.fill(value), in: Capsule())
    }
}

/// Every rated episode along the show (or each season's average): a smooth line through dots coloured by
/// rating, seasons as alternating bands, and (episodes only) a moving-average trendline in the accent. Touching
/// the chart names the nearest point; its name opens the episode.
private struct RatingsTimelineView: View {
    let grid: RatingGridModel
    let onOpen: (Episode) -> Void

    @Environment(\.polarAccent) private var accent
    @State private var bySeasons = false
    @State private var showTrend = true
    @State private var selected: Int?

    private struct Point: Identifiable {
        let x: Int
        let rating: Double
        let season: UInt32
        let label: String
        let episode: Episode?
        var id: Int { x }
    }

    private var points: [Point] {
        if bySeasons {
            return grid.rows.compactMap { row in row.average.map { (row, $0) } }.enumerated().map { i, pair in
                Point(x: i, rating: pair.1, season: pair.0.season, label: "Season \(pair.0.season) · average \(RatingScale.format(pair.1))", episode: nil)
            }
        }
        var out: [Point] = []
        for row in grid.rows {
            for cell in row.cells {
                guard cell.released, let r = cell.rating else { continue }
                let e = cell.episode
                out.append(Point(x: out.count, rating: r, season: row.season, label: "S\(e.season) E\(e.episode)\(e.title.isEmpty ? "" : " · \(e.title)") · ★ \(RatingScale.format(r))", episode: e))
            }
        }
        return out
    }

    /// A moving average over about a twentieth of the show (`trend`).
    private func trend(_ values: [Double]) -> [Double] {
        let half = max(2, Int((Double(values.count) / 20).rounded()))
        return values.indices.map { i in
            let lo = max(0, i - half)
            let hi = min(values.count - 1, i + half)
            return values[lo...hi].reduce(0, +) / Double(hi - lo + 1)
        }
    }

    var body: some View {
        let pts = points
        let low = max(0, floor((pts.map(\.rating).min() ?? 5) - 0.4))
        let trendValues = !bySeasons && showTrend && pts.count > 4 ? trend(pts.map(\.rating)) : []
        let allBands = rawSeasonBands(pts)
        let labeledBands = spacedSeasonBands(allBands, total: pts.count)

        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Picker("Points", selection: $bySeasons) {
                    Text("Episodes").tag(false)
                    Text("Seasons").tag(true)
                }
                .pickerStyle(.segmented)
                .frame(maxWidth: 220)
                Spacer()
                if !bySeasons {
                    Toggle("Trendline", isOn: $showTrend)
                        .font(.polar(14, weight: .medium))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .tint(accent)
                        .fixedSize()
                }
            }
            .padding(.horizontal, 16)

            if pts.isEmpty {
                Text("No rated episodes to chart yet.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.inkTertiary)
                    .frame(maxWidth: .infinity, minHeight: 200)
            } else {
                Chart {
                    ForEach(Array(allBands.enumerated()), id: \.offset) { i, band in
                        if i % 2 == 1 {
                            RectangleMark(
                                xStart: .value("From", Double(band.from) - 0.5),
                                xEnd: .value("To", Double(band.to) + 0.5),
                                yStart: .value("Low", low),
                                yEnd: .value("High", 10)
                            )
                            .foregroundStyle(PolarColors.fill1)
                        }
                    }
                    ForEach(pts) { p in
                        LineMark(x: .value("Episode", p.x), y: .value("Rating", p.rating), series: .value("Line", "ratings"))
                            .interpolationMethod(.monotone)
                            .foregroundStyle(PolarColors.inkTertiary)
                            .lineStyle(StrokeStyle(lineWidth: 1.5))
                    }
                    if !trendValues.isEmpty {
                        ForEach(Array(trendValues.enumerated()), id: \.offset) { i, v in
                            AreaMark(x: .value("Episode", i), yStart: .value("Low", low), yEnd: .value("Trend", v))
                                .interpolationMethod(.monotone)
                                .foregroundStyle(LinearGradient(colors: [accent.opacity(0.3), accent.opacity(0)], startPoint: .top, endPoint: .bottom))
                            LineMark(x: .value("Episode", i), y: .value("Trend", v), series: .value("Line", "trend"))
                                .interpolationMethod(.monotone)
                                .foregroundStyle(accent)
                                .lineStyle(StrokeStyle(lineWidth: 2.5, lineCap: .round))
                        }
                    }
                    ForEach(pts) { p in
                        PointMark(x: .value("Episode", p.x), y: .value("Rating", p.rating))
                            .foregroundStyle(RatingScale.fill(p.rating))
                            .symbolSize(selected == p.x ? 120 : (bySeasons ? 90 : (pts.count > 150 ? 18 : 36)))
                            .annotation(position: .top, spacing: 4) {
                                if bySeasons {
                                    Text(RatingScale.format(p.rating))
                                        .font(.polar(10, weight: .bold).monospacedDigit())
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                            }
                    }
                    if let selected, let p = pts.first(where: { $0.x == selected }) {
                        RuleMark(x: .value("Selected", p.x))
                            .foregroundStyle(PolarColors.inkTertiary)
                    }
                }
                .chartYScale(domain: low...10)
                .chartXScale(domain: -0.5...(Double(pts.count) - 0.5))
                .chartXAxis {
                    AxisMarks(values: labeledBands.map { ($0.from + $0.to) / 2 }) { value in
                        if let x = value.as(Int.self), let band = labeledBands.first(where: { ($0.from + $0.to) / 2 == x }) {
                            AxisValueLabel { Text("S\(band.season)").font(.polar(10)) }
                        }
                    }
                }
                .chartYAxis {
                    AxisMarks(position: .leading, values: .stride(by: 1)) { _ in
                        AxisGridLine().foregroundStyle(PolarColors.hairline)
                        AxisValueLabel().foregroundStyle(PolarColors.inkSecondary)
                    }
                }
                .chartXSelection(value: $selected)
                .sensoryFeedback(.selection, trigger: selected)
                .frame(height: 260)
                .padding(.horizontal, 16)

                Group {
                    if let selected, let p = pts.first(where: { $0.x == selected }) {
                        Button {
                            if let e = p.episode { onOpen(e) }
                        } label: {
                            HStack(spacing: 8) {
                                Circle().fill(RatingScale.fill(p.rating)).frame(width: 10, height: 10)
                                Text(p.label).font(.polar(14, weight: .semibold)).foregroundStyle(PolarColors.ink).lineLimit(1)
                                if p.episode != nil {
                                    Image(systemName: "play.fill").font(.polar(11)).foregroundStyle(PolarColors.inkSecondary)
                                }
                            }
                            .padding(.horizontal, 16)
                            .frame(minHeight: 44)
                            .background(PolarColors.fill3, in: Capsule())
                        }
                        .buttonStyle(PolarPressStyle())
                    } else {
                        Text("Touch or drag on the chart to inspect an episode.")
                            .font(.polar(13))
                            .foregroundStyle(PolarColors.inkTertiary)
                            .frame(minHeight: 44)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 16)
            }
        }
        .onChange(of: bySeasons) { _, _ in selected = nil }
    }

    private func rawSeasonBands(_ pts: [Point]) -> [(season: UInt32, from: Int, to: Int)] {
        var out: [(season: UInt32, from: Int, to: Int)] = []
        for p in pts {
            if let last = out.last, last.season == p.season {
                out[out.count - 1].to = p.x
            } else {
                out.append((p.season, p.x, p.x))
            }
        }
        return out
    }

    /// Leaves out crowded season labels (`spacedLabels` in `EpisodeRatingsViews.tsx`).
    private func spacedSeasonBands(_ bands: [(season: UInt32, from: Int, to: Int)], total: Int) -> [(season: UInt32, from: Int, to: Int)] {
        guard bands.count > 8 else { return bands }
        let gap = max(1, Int(Double(total) * 0.085))
        var kept: [(season: UInt32, from: Int, to: Int)] = []
        var lastMid = -Int.max / 2
        for b in bands {
            let mid = (b.from + b.to) / 2
            if mid - lastMid >= gap {
                kept.append(b)
                lastMid = mid
            }
        }
        return kept
    }
}

/// One season at a time: its episodes as rows with their rating, title, number, air date and votes.
private struct RatingsEpisodeList: View {
    enum SortMode: String, CaseIterable, Identifiable {
        case episode = "Episode"
        case highest = "Highest"
        case lowest = "Lowest"
        var id: String { rawValue }
    }

    let grid: RatingGridModel
    let onOpen: (Episode) -> Void
    @Environment(\.motionReduced) private var reduceMotion
    @State private var season: UInt32?
    @State private var sortMode: SortMode = .episode

    private static let votesFormat: NumberFormatter = {
        let f = NumberFormatter()
        f.numberStyle = .decimal
        f.maximumFractionDigits = 1
        return f
    }()

    private func sortedCells(_ cells: [RatingGridModel.Cell]) -> [RatingGridModel.Cell] {
        switch sortMode {
        case .episode:
            return cells
        case .highest:
            return cells.sorted { a, b in
                switch (a.rating, b.rating) {
                case let (ra?, rb?): return ra != rb ? ra > rb : a.episode.episode < b.episode.episode
                case (_?, nil): return true
                case (nil, _?): return false
                case (nil, nil): return a.episode.episode < b.episode.episode
                }
            }
        case .lowest:
            return cells.sorted { a, b in
                switch (a.rating, b.rating) {
                case let (ra?, rb?): return ra != rb ? ra < rb : a.episode.episode < b.episode.episode
                case (_?, nil): return true
                case (nil, _?): return false
                case (nil, nil): return a.episode.episode < b.episode.episode
                }
            }
        }
    }

    var body: some View {
        let row = grid.rows.first { $0.season == season } ?? grid.rows.first
        let displayed = sortedCells(row?.cells ?? [])

        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Menu {
                    ForEach(grid.rows) { r in
                        Button {
                            season = r.season
                        } label: {
                            if r.season == row?.season {
                                Label("Season \(r.season)", systemImage: "checkmark")
                            } else {
                                Text("Season \(r.season)")
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Text("Season \(row?.season ?? 1)").font(.polar(16, weight: .semibold))
                        Image(systemName: "chevron.down").font(.polar(11, weight: .bold))
                    }
                    .foregroundStyle(PolarColors.ink)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 44)
                    .background(PolarColors.fill3, in: Capsule())
                }

                Menu {
                    ForEach(SortMode.allCases) { mode in
                        Button {
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) { sortMode = mode }
                        } label: {
                            if sortMode == mode {
                                Label(mode.rawValue, systemImage: "checkmark")
                            } else {
                                Text(mode.rawValue)
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "arrow.up.arrow.down").font(.polar(11, weight: .semibold))
                        Text(sortMode.rawValue).font(.polar(13, weight: .semibold))
                    }
                    .foregroundStyle(PolarColors.inkSecondary)
                    .padding(.horizontal, 12)
                    .frame(minHeight: 44)
                    .background(sortMode == .episode ? PolarColors.fill2 : PolarColors.fill4, in: Capsule())
                }

                Spacer()
                if let avg = row?.average {
                    HStack(spacing: 6) {
                        Text("Avg").font(.polar(12)).foregroundStyle(PolarColors.inkSecondary)
                        SeasonAverageBadge(value: avg)
                    }
                }
            }
            .padding(.horizontal, 16)

            ScrollView(showsIndicators: false) {
                LazyVStack(spacing: 4) {
                    ForEach(displayed) { cell in
                        Button {
                            onOpen(cell.episode)
                        } label: {
                            HStack(spacing: 12) {
                                Text(cell.released ? (cell.rating.map(RatingScale.format) ?? "–") : "·")
                                    .font(.polar(14, weight: .bold).monospacedDigit())
                                    .foregroundStyle(cell.released ? (cell.rating.map(RatingScale.ink) ?? PolarColors.inkTertiary) : PolarColors.inkTertiary.opacity(0.7))
                                    .frame(width: 44, height: 32)
                                    .background((cell.released ? cell.rating.map(RatingScale.fill) : nil) ?? PolarColors.fill2, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(cell.episode.title.isEmpty ? "Episode \(cell.episode.episode)" : cell.episode.title)
                                        .font(.polar(15, weight: .semibold))
                                        .foregroundStyle(PolarColors.ink)
                                        .lineLimit(1)
                                    Text("Episode \(cell.episode.episode)\(cell.released ? (EpisodeState(cell.episode, progress: nil).releaseDate.map { " · \(EpisodeState.fullDate.string(from: $0))" } ?? "") : " · Not out yet")")
                                        .font(.polar(12).monospacedDigit())
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                                Spacer(minLength: 6)
                                if let votes = cell.votes {
                                    Text("\(Self.compact(votes)) votes")
                                        .font(.polar(12).monospacedDigit())
                                        .foregroundStyle(PolarColors.inkTertiary)
                                }
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(PolarColors.fill1, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(!cell.released)
                    }
                }
                .padding(.horizontal, 16)
            }
        }
    }

    private static func compact(_ v: UInt64) -> String {
        let d = Double(v)
        if d >= 1_000_000 { return (votesFormat.string(from: NSNumber(value: d / 1_000_000)) ?? "") + "M" }
        if d >= 1_000 { return (votesFormat.string(from: NSNumber(value: d / 1_000)) ?? "") + "K" }
        return "\(v)"
    }
}
