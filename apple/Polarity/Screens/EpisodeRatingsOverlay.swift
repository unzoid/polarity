import Charts
import PolarKit
import SwiftUI

/// A show's episode ratings, arranged for the views (`ratingGrid` in lib/library/episodeRatings.ts): a row per
/// season, a cell per episode with its IMDb rating (when rated) and step on the colour scale, and the season's
/// average.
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
            return rated.isEmpty ? nil : rated.reduce(0, +) / Double(rated.count)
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
}

/// Episode Ratings (desk/RatingsOverlay.tsx + components/title/EpisodeRatingsViews.tsx): a full-screen frosted
/// overlay, its title and the show's name floating at the top, the views (Grid, Wrapped, Timeline, Episode
/// List) under a segmented control, one legend for them all, and the round white close at the foot. Any episode
/// opens through `onOpen`.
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
    let onOpen: (Episode) -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.motionReduced) private var reduceMotion
    @AppStorage("polar.episodeRatingsView") private var storedView = ChartView.grid.rawValue
    @AppStorage("polar.episodeRatingsAxis") private var horizontal = false
    @State private var direction: Edge = .trailing

    private var view: ChartView { ChartView(rawValue: storedView) ?? .grid }

    var body: some View {
        ZStack(alignment: .bottom) {
            Group {
                if reduceTransparency {
                    Color.black.opacity(0.95)
                } else {
                    Rectangle().fill(.ultraThinMaterial).overlay(Color.black.opacity(0.6))
                }
            }
            .ignoresSafeArea()

            VStack(spacing: 14) {
                VStack(spacing: 4) {
                    Text("Episode Ratings")
                        .font(.polar(22, weight: .bold))
                        .tracking(-0.3)
                        .foregroundStyle(.white)
                    Text(showName)
                        .font(.polar(14, weight: .medium))
                        .foregroundStyle(.white.opacity(0.5))
                        .lineLimit(1)
                }
                .padding(.top, 14)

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
                    .padding(.bottom, 92)
            }

            Button {
                dismiss()
            } label: {
                Image(systemName: "xmark")
                    .font(.polar(22, weight: .semibold))
                    .foregroundStyle(.black)
                    .frame(width: 58, height: 58)
                    .background(Color.white, in: Circle())
                    .shadow(color: .black.opacity(0.4), radius: 16, y: 6)
            }
            .buttonStyle(.plain)
            .padding(.bottom, 22)
            .accessibilityLabel("Close")
        }
        .presentationBackground(.clear)
        .preferredColorScheme(.dark)
    }

    private var slide: AnyTransition {
        reduceMotion ? .opacity : .asymmetric(
            insertion: .move(edge: direction).combined(with: .opacity),
            removal: .move(edge: direction == .trailing ? .leading : .trailing).combined(with: .opacity)
        )
    }

    private func open(_ ep: Episode) {
        dismiss()
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(350))
            onOpen(ep)
        }
    }

    private var axisToggle: some View {
        HStack(spacing: 2) {
            axisButton(horizontal: false, label: "Seasons as columns")
            axisButton(horizontal: true, label: "Seasons as rows")
        }
        .padding(3)
        .background(Color.white.opacity(0.1), in: Capsule())
    }

    private func axisButton(horizontal value: Bool, label: String) -> some View {
        Button {
            withAnimation(.spring(duration: 0.35, bounce: 0)) { horizontal = value }
        } label: {
            Canvas { ctx, size in
                let u = size.width / 16
                for i in 0..<3 {
                    let o = [1, 0.72, 0.45][i]
                    let r = value
                        ? CGRect(x: 2.5 * u, y: (2 + CGFloat(i) * 4.4) * u, width: 11 * u, height: 3.2 * u)
                        : CGRect(x: (2 + CGFloat(i) * 4.4) * u, y: 2.5 * u, width: 3.2 * u, height: 11 * u)
                    ctx.fill(Path(roundedRect: r, cornerRadius: u), with: .color(.white.opacity(o)))
                }
            }
            .frame(width: 16, height: 16)
            .opacity(horizontal == value ? 1 : 0.45)
            .frame(width: 34, height: 28)
            .background(horizontal == value ? Color.white.opacity(0.18) : .clear, in: Capsule())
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
                        Text(s.label).font(.polar(12, weight: .medium)).foregroundStyle(.white.opacity(0.85))
                        Text(range).font(.polar(12)).foregroundStyle(.white.opacity(0.45))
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
private struct RatingCellView: View {
    let cell: RatingGridModel.Cell
    var width: CGFloat = 44
    var height: CGFloat = 32
    let onOpen: (Episode) -> Void

    var body: some View {
        Button {
            onOpen(cell.episode)
        } label: {
            Text(cell.rating.map(RatingScale.format) ?? "–")
                .font(.polar(13, weight: .bold).monospacedDigit())
                .foregroundStyle(cell.rating.map(RatingScale.ink) ?? .white.opacity(0.4))
                .frame(width: width, height: height)
                .background(cell.rating.map(RatingScale.fill) ?? Color.white.opacity(0.07), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
        }
        .buttonStyle(PosterPressStyle())
        .disabled(!cell.released)
        .opacity(cell.released ? 1 : 0.35)
        .contextMenu {
            Button {
                onOpen(cell.episode)
            } label: {
                Label("Play S\(cell.episode.season) E\(cell.episode.episode)", systemImage: "play.fill")
            }
        } preview: {
            VStack(alignment: .leading, spacing: 6) {
                PolarImage(url: cell.episode.thumbnail, maxPixelSize: 600).frame(width: 280, height: 158).clipped()
                Text("S\(cell.episode.season) E\(cell.episode.episode) · \(cell.episode.title)")
                    .font(.polar(.headline)).foregroundStyle(.white).padding(.horizontal, 12)
                Text(cell.rating.map { "★ \(RatingScale.format($0))" } ?? "No rating")
                    .font(.polar(.subheadline)).foregroundStyle(.white.opacity(0.7)).padding(.horizontal, 12).padding(.bottom, 12)
            }
            .frame(width: 280)
            .background(Color(white: 0.1))
        }
        .accessibilityLabel("Season \(cell.episode.season), episode \(cell.episode.episode), \(cell.episode.title), \(cell.rating.map { "rated \(RatingScale.format($0))" } ?? "no rating")")
    }
}

/// The Grid: a column per season and a row per episode (or, turned, a row per season), averages at the end.
private struct RatingsGridView: View {
    let grid: RatingGridModel
    let horizontal: Bool
    let onOpen: (Episode) -> Void

    var body: some View {
        ScrollView([.horizontal, .vertical], showsIndicators: false) {
            Grid(horizontalSpacing: 4, verticalSpacing: 4) {
                if horizontal {
                    GridRow {
                        label("").frame(width: 34)
                        ForEach(0..<grid.columns, id: \.self) { c in label("E\(c + 1)").frame(width: 44) }
                        label("Avg").frame(width: 46)
                    }
                    ForEach(grid.rows) { row in
                        GridRow {
                            label("S\(row.season)").frame(width: 34, alignment: .trailing)
                            ForEach(0..<grid.columns, id: \.self) { c in
                                if c < row.cells.count { RatingCellView(cell: row.cells[c], onOpen: onOpen) } else { Color.clear.frame(width: 44, height: 32) }
                            }
                            average(row.average)
                        }
                    }
                } else {
                    GridRow {
                        label("").frame(width: 34)
                        ForEach(grid.rows) { row in label("S\(row.season)").frame(width: 44) }
                    }
                    ForEach(0..<grid.columns, id: \.self) { r in
                        GridRow {
                            label("E\(r + 1)").frame(width: 34, alignment: .trailing)
                            ForEach(grid.rows) { row in
                                if r < row.cells.count { RatingCellView(cell: row.cells[r], onOpen: onOpen) } else { Color.clear.frame(width: 44, height: 32) }
                            }
                        }
                    }
                    GridRow {
                        label("Avg").frame(width: 34, alignment: .trailing)
                        ForEach(grid.rows) { row in average(row.average) }
                    }
                    .padding(.top, 6)
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
        }
    }

    private func label(_ text: String) -> some View {
        Text(text)
            .font(.polar(11, weight: .semibold).monospacedDigit())
            .foregroundStyle(.white.opacity(0.55))
    }

    @ViewBuilder
    private func average(_ avg: Double?) -> some View {
        if let avg {
            Text(RatingScale.format(avg))
                .font(.polar(13, weight: .heavy).monospacedDigit())
                .foregroundStyle(.white)
                .frame(width: 44, height: 32)
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(RatingScale.fill(avg), lineWidth: 1.6))
        } else {
            Text("–").foregroundStyle(.white.opacity(0.4)).frame(width: 44, height: 32)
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
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(spacing: 8) {
                            Text("Season \(row.season)")
                                .font(.polar(17, weight: .bold))
                                .foregroundStyle(.white)
                            if let avg = row.average { SeasonAverageBadge(value: avg) }
                        }
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 104), spacing: 8)], spacing: 8) {
                            ForEach(Array(row.cells.enumerated()), id: \.element.id) { i, cell in
                                if cell.released { tile(cell, index: i) }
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
        let ink = cell.rating.map(RatingScale.ink) ?? .white
        return Button {
            onOpen(cell.episode)
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 4) {
                    Text("E\(index + 1)").font(.polar(11, weight: .bold).monospacedDigit())
                    Text(cell.episode.title).font(.polar(11, weight: .medium)).lineLimit(1).opacity(0.8)
                }
                Text(cell.rating.map(RatingScale.format) ?? "–")
                    .font(.polar(24, weight: .heavy).monospacedDigit())
            }
            .foregroundStyle(ink)
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(cell.rating.map(RatingScale.fill) ?? Color.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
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
                guard let r = cell.rating else { continue }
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
        let bands = seasonBands(pts)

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
                        .foregroundStyle(.white.opacity(0.8))
                        .tint(PolarColors.accent)
                        .fixedSize()
                }
            }
            .padding(.horizontal, 16)

            if pts.isEmpty {
                Text("No rated episodes to chart yet.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(.white.opacity(0.5))
                    .frame(maxWidth: .infinity, minHeight: 200)
            } else {
                Chart {
                    ForEach(Array(bands.enumerated()), id: \.offset) { i, band in
                        if i % 2 == 1 {
                            RectangleMark(
                                xStart: .value("From", Double(band.from) - 0.5),
                                xEnd: .value("To", Double(band.to) + 0.5),
                                yStart: .value("Low", low),
                                yEnd: .value("High", 10)
                            )
                            .foregroundStyle(Color.white.opacity(0.05))
                        }
                    }
                    ForEach(pts) { p in
                        LineMark(x: .value("Episode", p.x), y: .value("Rating", p.rating), series: .value("Line", "ratings"))
                            .interpolationMethod(.monotone)
                            .foregroundStyle(Color.white.opacity(0.35))
                            .lineStyle(StrokeStyle(lineWidth: 1.5))
                    }
                    if !trendValues.isEmpty {
                        ForEach(Array(trendValues.enumerated()), id: \.offset) { i, v in
                            AreaMark(x: .value("Episode", i), yStart: .value("Low", low), yEnd: .value("Trend", v))
                                .interpolationMethod(.monotone)
                                .foregroundStyle(LinearGradient(colors: [PolarColors.accent.opacity(0.3), PolarColors.accent.opacity(0)], startPoint: .top, endPoint: .bottom))
                            LineMark(x: .value("Episode", i), y: .value("Trend", v), series: .value("Line", "trend"))
                                .interpolationMethod(.monotone)
                                .foregroundStyle(PolarColors.accent)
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
                                        .foregroundStyle(.white.opacity(0.8))
                                }
                            }
                    }
                    if let selected, let p = pts.first(where: { $0.x == selected }) {
                        RuleMark(x: .value("Selected", p.x))
                            .foregroundStyle(Color.white.opacity(0.25))
                    }
                }
                .chartYScale(domain: low...10)
                .chartXScale(domain: -0.5...(Double(pts.count) - 0.5))
                .chartXAxis {
                    AxisMarks(values: bands.map { ($0.from + $0.to) / 2 }) { value in
                        if let x = value.as(Int.self), let band = bands.first(where: { ($0.from + $0.to) / 2 == x }) {
                            AxisValueLabel { Text("S\(band.season)").font(.polar(10)) }
                        }
                    }
                }
                .chartYAxis {
                    AxisMarks(position: .leading, values: .stride(by: 1)) { _ in
                        AxisGridLine().foregroundStyle(Color.white.opacity(0.08))
                        AxisValueLabel().foregroundStyle(Color.white.opacity(0.5))
                    }
                }
                .chartXSelection(value: $selected)
                .frame(height: 260)
                .padding(.horizontal, 16)

                Group {
                    if let selected, let p = pts.first(where: { $0.x == selected }) {
                        Button {
                            if let e = p.episode { onOpen(e) }
                        } label: {
                            HStack(spacing: 8) {
                                Circle().fill(RatingScale.fill(p.rating)).frame(width: 10, height: 10)
                                Text(p.label).font(.polar(14, weight: .semibold)).foregroundStyle(.white).lineLimit(1)
                                if p.episode != nil {
                                    Image(systemName: "play.fill").font(.polar(11)).foregroundStyle(.white.opacity(0.7))
                                }
                            }
                            .padding(.horizontal, 14)
                            .frame(height: 38)
                            .background(Color.white.opacity(0.12), in: Capsule())
                        }
                        .buttonStyle(.plain)
                    } else {
                        Text("Touch the chart to see an episode.")
                            .font(.polar(13))
                            .foregroundStyle(.white.opacity(0.4))
                            .frame(height: 38)
                    }
                }
                .frame(maxWidth: .infinity)
            }
        }
        .onChange(of: bySeasons) { _, _ in selected = nil }
    }

    private func seasonBands(_ pts: [Point]) -> [(season: UInt32, from: Int, to: Int)] {
        var out: [(season: UInt32, from: Int, to: Int)] = []
        for p in pts {
            if let last = out.last, last.season == p.season {
                out[out.count - 1].to = p.x
            } else {
                out.append((p.season, p.x, p.x))
            }
        }
        // Season names closer than ~6 % of the run would collide: keep every few.
        let gap = max(1, Int(Double(pts.count) * 0.09))
        var kept: [(season: UInt32, from: Int, to: Int)] = []
        var lastMid = -Int.max / 2
        for b in out {
            let mid = (b.from + b.to) / 2
            if mid - lastMid >= gap { kept.append(b); lastMid = mid }
        }
        return out.count <= 8 ? out : kept
    }
}

/// One season at a time: its episodes as rows with their rating, title, number, air date and votes.
private struct RatingsEpisodeList: View {
    let grid: RatingGridModel
    let onOpen: (Episode) -> Void
    @State private var season: UInt32?

    private static let votesFormat: NumberFormatter = {
        let f = NumberFormatter()
        f.numberStyle = .decimal
        f.maximumFractionDigits = 1
        return f
    }()

    var body: some View {
        let row = grid.rows.first { $0.season == season } ?? grid.rows.first
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Menu {
                    ForEach(grid.rows) { r in
                        Button("Season \(r.season)") { season = r.season }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Text("Season \(row?.season ?? 1)").font(.polar(16, weight: .semibold))
                        Image(systemName: "chevron.down").font(.polar(11, weight: .bold))
                    }
                    .foregroundStyle(.white)
                    .padding(.horizontal, 14)
                    .frame(height: 36)
                    .background(Color.white.opacity(0.12), in: Capsule())
                }
                Spacer()
                if let avg = row?.average {
                    HStack(spacing: 6) {
                        Text("Season average").font(.polar(13)).foregroundStyle(.white.opacity(0.6))
                        SeasonAverageBadge(value: avg)
                    }
                }
            }
            .padding(.horizontal, 16)

            ScrollView(showsIndicators: false) {
                LazyVStack(spacing: 2) {
                    ForEach(Array((row?.cells ?? []).enumerated()), id: \.element.id) { i, cell in
                        Button {
                            onOpen(cell.episode)
                        } label: {
                            HStack(spacing: 12) {
                                Text(cell.released ? (cell.rating.map(RatingScale.format) ?? "–") : "·")
                                    .font(.polar(14, weight: .bold).monospacedDigit())
                                    .foregroundStyle(cell.rating.map(RatingScale.ink) ?? .white.opacity(0.5))
                                    .frame(width: 44, height: 32)
                                    .background(cell.rating.map(RatingScale.fill) ?? Color.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(cell.episode.title.isEmpty ? "Episode \(cell.episode.episode)" : cell.episode.title)
                                        .font(.polar(15, weight: .semibold))
                                        .foregroundStyle(.white)
                                        .lineLimit(1)
                                    Text("Episode \(i + 1)\(cell.released ? (EpisodeState(cell.episode, progress: nil).releaseDate.map { " · \(EpisodeState.fullDate.string(from: $0))" } ?? "") : " · Not out yet")")
                                        .font(.polar(12).monospacedDigit())
                                        .foregroundStyle(.white.opacity(0.5))
                                }
                                Spacer(minLength: 6)
                                if let votes = cell.votes {
                                    Text("\(Self.compact(votes)) votes")
                                        .font(.polar(12).monospacedDigit())
                                        .foregroundStyle(.white.opacity(0.45))
                                }
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(Color.white.opacity(0.04), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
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
