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
        var releaseDate: Date? = nil
        var id: String { episode.id }
        var step: Int? { rating.map(RatingScale.step) }
    }

    struct Row: Identifiable {
        let season: UInt32
        let cells: [Cell]
        let releasedCells: [Cell]
        let average: Double?
        var id: UInt32 { season }

        init(season: UInt32, cells: [Cell]) {
            self.season = season
            self.cells = cells
            var released: [Cell] = []
            released.reserveCapacity(cells.count)
            var sum = 0.0
            var ratedCount = 0
            for cell in cells {
                if cell.released {
                    released.append(cell)
                    if let rating = cell.rating {
                        sum += rating
                        ratedCount += 1
                    }
                }
            }
            self.releasedCells = released
            if ratedCount > 0 {
                let raw = sum / Double(ratedCount)
                self.average = (raw * 10).rounded() / 10
            } else {
                self.average = nil
            }
        }
    }

    let rows: [Row]
    let columns: Int
    /// Too few rated to say anything: no chart (`showRatingGrid`: at least 6, and half of those out).
    let worthShowing: Bool
    let ratedCells: [Cell]
    let overallAverage: Double?
    let highestRatedCell: Cell?

    init(episodes: [Episode], ratings: [String: EpisodeRatingInfo]) {
        let regular = episodes.filter { $0.season > 0 }
        let bySeason = Dictionary(grouping: regular, by: \.season)
        let now = Date()

        var builtRows: [Row] = []
        builtRows.reserveCapacity(bySeason.count)
        var maxCols = 0
        var releasedCount = 0
        var ratedList: [Cell] = []
        var ratingSum = 0.0
        var bestCell: Cell?

        for season in bySeason.keys.sorted() {
            let sortedEps = (bySeason[season] ?? []).sorted { $0.episode < $1.episode }
            var cells: [Cell] = []
            cells.reserveCapacity(sortedEps.count)
            for ep in sortedEps {
                let r = ratings["\(ep.season):\(ep.episode)"]
                let state = EpisodeState(ep, progress: nil, now: now)
                let cell = Cell(
                    episode: ep,
                    rating: r?.rating,
                    votes: r?.votes,
                    released: !state.unreleased,
                    releaseDate: state.releaseDate
                )
                cells.append(cell)
                if cell.released {
                    releasedCount += 1
                    if let score = cell.rating {
                        ratedList.append(cell)
                        ratingSum += score
                        if let curBest = bestCell {
                            let curScore = curBest.rating ?? 0
                            if curScore < score || (curScore == score && (curBest.votes ?? 0) < (cell.votes ?? 0)) {
                                bestCell = cell
                            }
                        } else {
                            bestCell = cell
                        }
                    }
                }
            }
            if cells.count > maxCols {
                maxCols = cells.count
            }
            builtRows.append(Row(season: season, cells: cells))
        }

        rows = builtRows
        columns = maxCols
        ratedCells = ratedList
        worthShowing = ratedList.count >= 6 && Double(ratedList.count) >= Double(releasedCount) * 0.5
        if !ratedList.isEmpty {
            let raw = ratingSum / Double(ratedList.count)
            overallAverage = (raw * 10).rounded() / 10
        } else {
            overallAverage = nil
        }
        highestRatedCell = bestCell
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

        var localizedShortLabel: String {
            switch self {
            case .grid: PolarL10n.string("apple_detail.layoutGrid", defaultValue: "Grid")
            case .wrapped: PolarL10n.string("apple_detail.ratingsViewWrapped", defaultValue: "Wrapped")
            case .timeline: PolarL10n.string("apple_detail.ratingsViewTimeline", defaultValue: "Timeline")
            case .list: PolarL10n.string("apple_detail.layoutList", defaultValue: "List")
            }
        }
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
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @AppStorage("polar.episodeRatingsView") private var storedView = ChartView.grid.rawValue
    @AppStorage("polar.episodeRatingsAxis") private var horizontal = false
    @State private var direction: Edge = .trailing
    @State private var dragY: CGFloat = 0
    @State private var dragBaseY: CGFloat = 0
    @State private var isDraggingDismiss = false
    @State private var isDismissingOverlay = false
    @State private var didInvokeDismiss = false
    @State private var dismissFade: Double = 1
    @State private var dragOffsetTracker = LiveDragOffsetTracker()
    @State private var deferredOpenTask: Task<Void, Never>?
    @State private var dismissSafetyTask: Task<Void, Never>?
    @GestureState private var dismissDragLive = false

    private var isCompactHeight: Bool { verticalSizeClass == .compact }

    private var view: ChartView { ChartView(rawValue: storedView) ?? .grid }

    private var frostedTint: Color {
        PolarColors.titlePage.opacity(colorScheme == .light ? 0.80 : 0.84)
    }

    private var opaqueBackdrop: Color {
        PolarColors.titlePage
    }

    private var crownTint: Color {
        colorScheme == .light ? Color(hex: 0xA67600) : PolarColors.imdbGold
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
            .opacity(max(0.0, max(0.25, 1.0 - Double(dragY) / 360.0) * dismissFade))
            .ignoresSafeArea()

            VStack(spacing: isCompactHeight ? 6 : 14) {
                if isCompactHeight {
                    compactHeaderBar
                    Rectangle()
                        .fill(PolarColors.hairline)
                        .frame(height: 0.75)
                } else {
                    headerArea

                    HStack(spacing: 8) {
                        chartPicker
                            .frame(maxWidth: 360)

                        if view == .grid {
                            axisToggle
                                .transition(reduceMotion ? .opacity : .scale(scale: 0.85).combined(with: .opacity))
                        }
                    }
                    .padding(.horizontal, 16)
                }

                ZStack {
                    switch view {
                    case .grid:
                        ZStack {
                            RatingsGridView(grid: grid, horizontal: horizontal, onOpen: open)
                                .id(horizontal)
                                .transition(.opacity)
                        }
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

                RatingsLegend(compact: isCompactHeight)
                    .padding(.bottom, isCompactHeight ? 4 : 8)
            }
            .modifier(LiveVerticalOffsetModifier(offsetY: dragY, tracker: dragOffsetTracker))
            .opacity(dismissFade)
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if !isCompactHeight {
                    Button {
                        PolarHaptics.selection()
                        dismiss()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.polar(22, weight: .semibold, relativeTo: .title2))
                            .foregroundStyle(PolarColors.pillInk)
                            .frame(width: 58, height: 58)
                            .background(PolarColors.pillLight, in: Circle())
                            .shadow(color: .black.opacity(colorScheme == .light ? 0.18 : 0.4), radius: 14, y: 5)
                    }
                    .buttonStyle(PolarPressStyle())
                    .opacity(dismissFade)
                    .padding(.top, 4)
                    .padding(.bottom, 14)
                    .accessibilityLabel(L10n.Common.close)
                }
            }
        }
        .allowsHitTesting(!isDismissingOverlay)
        .presentationBackground(.clear)
        .onChange(of: dismissDragLive) { _, active in
            if !active && isDraggingDismiss && !isDismissingOverlay {
                isDraggingDismiss = false
                dragBaseY = 0
                withAnimation(PolarMotion.adaptive(PolarMotion.snappy, reduced: reduceMotion)) {
                    dragY = 0
                }
            }
        }
        .onDisappear {
            deferredOpenTask?.cancel()
            deferredOpenTask = nil
            dismissSafetyTask?.cancel()
            dismissSafetyTask = nil
        }
    }

    private var chartPicker: some View {
        Picker(PolarL10n.string("apple_detail.ratingsChartPicker", defaultValue: "Chart"), selection: Binding(get: { view }, set: { next in
            guard next != view else { return }
            PolarHaptics.selection()
            let all = ChartView.allCases
            direction = (all.firstIndex(of: next) ?? 0) >= (all.firstIndex(of: view) ?? 0) ? .trailing : .leading
            withAnimation(PolarMotion.adaptive(PolarMotion.tabs, reduced: reduceMotion)) {
                storedView = next.rawValue
            }
        })) {
            ForEach(ChartView.allCases) { Text($0.localizedShortLabel).tag($0) }
        }
        .pickerStyle(.segmented)
    }

    private var compactHeaderBar: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 0) {
                Text(PolarL10n.string("apple_detail.episodeRatings", defaultValue: "Episode Ratings"))
                    .font(.polar(14, weight: .bold, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                    .minimumScaleFactor(0.82)
                Text(showName)
                    .font(.polar(11, weight: .medium, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineLimit(1)
            }
            .frame(minWidth: 90, alignment: .leading)

            if grid.overallAverage != nil || grid.highestRatedCell != nil {
                summaryStrip(compact: true)
            }

            Spacer(minLength: 4)

            chartPicker
                .frame(minWidth: 185, maxWidth: 240)

            if view == .grid {
                axisToggle
                    .transition(reduceMotion ? .opacity : .scale(scale: 0.85).combined(with: .opacity))
            }

            Button {
                PolarHaptics.selection()
                dismiss()
            } label: {
                Image(systemName: "xmark")
                    .font(.polar(14, weight: .semibold, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.ink.opacity(0.85))
                    .frame(width: 34, height: 34)
                    .background(PolarColors.fill3, in: Circle())
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L10n.Common.close)
        }
        .padding(.horizontal, 12)
        .padding(.top, 6)
        .padding(.bottom, 2)
        .frame(maxWidth: .infinity)
        .contentShape(Rectangle())
        .gesture(dismissDragGesture)
    }

    private var headerArea: some View {
        VStack(spacing: 8) {
            Capsule()
                .fill(PolarColors.inkTertiary.opacity(0.65))
                .frame(width: 36, height: 4)
                .padding(.top, 8)
                .accessibilityHidden(true)

            VStack(spacing: 3) {
                Text(PolarL10n.string("apple_detail.episodeRatings", defaultValue: "Episode Ratings"))
                    .polarText(.pageTitle)
                    .foregroundStyle(PolarColors.ink)
                Text(showName)
                    .polarText(.meta)
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineLimit(1)
            }
            .padding(.horizontal, 16)

            if grid.overallAverage != nil || grid.highestRatedCell != nil {
                summaryStrip(compact: false)
                    .padding(.horizontal, 16)
            }
        }
        .frame(maxWidth: .infinity)
        .contentShape(Rectangle())
        .gesture(dismissDragGesture)
    }

    private var dismissDragGesture: some Gesture {
        DragGesture(minimumDistance: 12)
            .updating($dismissDragLive) { _, state, _ in
                state = true
            }
            .onChanged { value in
                guard !isDismissingOverlay else { return }
                let dx = value.translation.width
                let dy = value.translation.height
                if !isDraggingDismiss {
                    let liveY = dragOffsetTracker.liveOffsetY
                    let regrabbing = liveY > 1
                    guard abs(dy) > abs(dx), (regrabbing || dy > 0) else { return }
                    dragBaseY = liveY
                    isDraggingDismiss = true
                }
                let nextY = max(0, dragBaseY + dy * 0.72)
                var tx = Transaction()
                tx.disablesAnimations = true
                withTransaction(tx) {
                    dragY = nextY
                }
            }
            .onEnded { value in
                guard isDraggingDismiss, !isDismissingOverlay else { return }
                isDraggingDismiss = false
                let effectiveDy = max(0, dragBaseY + value.translation.height * 0.72)
                let predictedDelta = (value.predictedEndTranslation.height - value.translation.height) * 0.72
                let threshold: CGFloat = isCompactHeight ? 52 : 72
                if effectiveDy > threshold || (predictedDelta > 86 && effectiveDy > 18) {
                    performDragDismiss(
                        currentOffset: effectiveDy,
                        extraTravel: max(140, min(320, predictedDelta * 0.45))
                    )
                } else {
                    dragBaseY = 0
                    withAnimation(PolarMotion.adaptive(PolarMotion.snappy, reduced: reduceMotion)) {
                        dragY = 0
                    }
                }
            }
    }

    private func finishDragDismiss() {
        guard !didInvokeDismiss else { return }
        didInvokeDismiss = true
        dismissSafetyTask?.cancel()
        dismissSafetyTask = nil
        var tx = Transaction()
        tx.disablesAnimations = true
        withTransaction(tx) {
            dismiss()
        }
    }

    private func performDragDismiss(currentOffset: CGFloat, extraTravel: CGFloat) {
        guard !isDismissingOverlay else { return }
        isDismissingOverlay = true
        dismissSafetyTask?.cancel()

        if reduceMotion {
            withAnimation(PolarMotion.reduced, completionCriteria: .removed) {
                dismissFade = 0
            } completion: {
                finishDragDismiss()
            }
        } else {
            withAnimation(PolarMotion.quick, completionCriteria: .removed) {
                dragY = currentOffset + extraTravel
                dismissFade = 0
            } completion: {
                finishDragDismiss()
            }
        }

        dismissSafetyTask = Task { @MainActor in
            do {
                try await Task.sleep(for: .milliseconds(260))
            } catch {
                return
            }
            guard !Task.isCancelled else { return }
            finishDragDismiss()
        }
    }

    private func summaryStrip(compact: Bool) -> some View {
        HStack(spacing: compact ? 6 : 8) {
            if let avg = grid.overallAverage {
                HStack(spacing: compact ? 4 : 5) {
                    Text(PolarL10n.string("apple_detail.averageShort", defaultValue: "Avg"))
                        .font(.polar(11, weight: .semibold, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                    SeasonAverageBadge(value: avg)
                }
                .padding(.horizontal, compact ? 7 : 10)
                .padding(.vertical, compact ? 3 : 5)
                .background(PolarColors.titleCard, in: Capsule())
                .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                .fixedSize(horizontal: true, vertical: false)
                .accessibilityElement(children: .combine)
                .accessibilityLabel(
                    PolarL10n.format("apple_detail.showAverageAccessibility", defaultValue: "Show average %1$@ out of 10", RatingScale.format(avg))
                )
            }

            if let best = grid.highestRatedCell, let score = best.rating {
                Button {
                    PolarHaptics.impact(.light)
                    open(best.episode)
                } label: {
                    HStack(spacing: compact ? 4 : 5) {
                        Image(systemName: "crown.fill")
                            .font(.polar(10, weight: .bold, relativeTo: .caption2))
                            .foregroundStyle(crownTint)
                        Text(
                            PolarL10n.format(
                                "apple_detail.bestEpisodeCompact",
                                defaultValue: "Best: S%1$lldE%2$lld",
                                Int64(best.episode.season),
                                Int64(best.episode.episode)
                            )
                        )
                            .font(.polar(compact ? 11 : 12, weight: .semibold, relativeTo: .caption).monospacedDigit())
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                            .minimumScaleFactor(0.85)
                        Text(RatingScale.format(score))
                            .font(.polar(11, weight: .bold, relativeTo: .caption2).monospacedDigit())
                            .foregroundStyle(RatingScale.ink(score))
                            .padding(.horizontal, compact ? 5 : 6)
                            .padding(.vertical, 2)
                            .background(RatingScale.fill(score), in: Capsule())
                    }
                    .padding(.horizontal, compact ? 7 : 10)
                    .padding(.vertical, compact ? 3 : 5)
                    .background(PolarColors.titleCard, in: Capsule())
                    .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                    .frame(minHeight: compact ? 34 : 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(PolarPressStyle())
                .fixedSize(horizontal: true, vertical: false)
                .accessibilityLabel(
                    PolarL10n.format(
                        "apple_detail.jumpToHighestRatedAccessibility",
                        defaultValue: "Jump to highest rated episode, Season %1$lld Episode %2$lld, rated %3$@",
                        Int64(best.episode.season),
                        Int64(best.episode.episode),
                        RatingScale.format(score)
                    )
                )
            }
        }
    }

    private var slide: AnyTransition {
        .polarSwap(from: direction, reduced: reduceMotion)
    }

    private func open(_ ep: Episode) {
        if deferOpenToPresenter {
            onOpen(ep)
            dismiss()
        } else {
            deferredOpenTask?.cancel()
            dismiss()
            deferredOpenTask = Task { @MainActor in
                do {
                    try await Task.sleep(for: .milliseconds(250))
                } catch {
                    return
                }
                guard !Task.isCancelled else { return }
                deferredOpenTask = nil
                onOpen(ep)
            }
        }
    }

    private var axisToggle: some View {
        HStack(spacing: 2) {
            axisButton(
                horizontal: false,
                label: PolarL10n.string("apple_detail.seasonsAsColumns", defaultValue: "Seasons as columns")
            )
            axisButton(
                horizontal: true,
                label: PolarL10n.string("apple_detail.seasonsAsRows", defaultValue: "Seasons as rows")
            )
        }
        .padding(3)
        .background(PolarColors.titleFill, in: Capsule())
        .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
    }

    private func axisButton(horizontal value: Bool, label: String) -> some View {
        Button {
            guard horizontal != value else { return }
            PolarHaptics.selection()
            withAnimation(PolarMotion.adaptive(PolarMotion.ui, reduced: reduceMotion)) { horizontal = value }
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
            .frame(width: isCompactHeight ? 32 : 44, height: isCompactHeight ? 26 : 34)
            .background(
                horizontal == value ? (colorScheme == .light ? PolarColors.surface : PolarColors.fill4) : .clear,
                in: Capsule()
            )
            .frame(minHeight: isCompactHeight ? 30 : 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(horizontal == value ? .isSelected : [])
    }
}

/// The scale's steps, each a swatch, name and range ("9.7+", "8–9", "under 5").
struct RatingsLegend: View {
    var compact: Bool = false

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            let steps = RatingScale.steps
            HStack(spacing: compact ? 10 : 14) {
                ForEach(Array(steps.indices.reversed()), id: \.self) { i in
                    let s = steps[i]
                    let next = i + 1 < steps.count ? steps[i + 1].min : nil
                    let range = i == 0
                        ? PolarL10n.string("apple_detail.ratingUnder5", defaultValue: "under 5")
                        : next.map { "\(Self.num(s.min))–\(Self.num($0))" } ?? "\(Self.num(s.min))+"
                    HStack(spacing: compact ? 4 : 5) {
                        Circle()
                            .fill(s.color)
                            .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                            .frame(width: compact ? 8 : 9, height: compact ? 8 : 9)
                        if compact {
                            Text(s.label)
                                .font(.polar(11, weight: .medium, relativeTo: .caption2))
                                .foregroundStyle(PolarColors.ink)
                        } else {
                            Text(s.label)
                                .polarText(.caption)
                                .foregroundStyle(PolarColors.ink)
                        }
                        Text(range)
                            .font(.polar(compact ? 11 : 12, weight: .regular, relativeTo: compact ? .caption2 : .caption).monospacedDigit())
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                }
            }
            .padding(.horizontal, compact ? 14 : 20)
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
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let epTitle = cell.episode.title.isEmpty
            ? L10n.Media.episodeNumber(episode: Int(cell.episode.episode))
            : cell.episode.title
        let a11ySuffix = cell.released
            ? (cell.rating.map { PolarL10n.format("apple_detail.ratedOutOfTen", defaultValue: "rated %1$@ out of 10", RatingScale.format($0)) }
                ?? PolarL10n.string("apple_detail.noRatingLower", defaultValue: "no rating"))
            : PolarL10n.string("apple_detail.notOutYetLower", defaultValue: "not out yet")
        let shape = RoundedRectangle(cornerRadius: PolarRadii.iconTile, style: .continuous)
        let isRated = cell.released && cell.rating != nil

        Button {
            PolarHaptics.impact(.light)
            onOpen(cell.episode)
        } label: {
            Text(cell.released ? (cell.rating.map(RatingScale.format) ?? "–") : "·")
                .font(.polar(13, weight: .bold, relativeTo: .caption).monospacedDigit())
                .foregroundStyle(cell.released ? (cell.rating.map(RatingScale.ink) ?? PolarColors.inkTertiary) : PolarColors.inkTertiary.opacity(0.7))
                .frame(width: width, height: height)
                .background(
                    (cell.released ? cell.rating.map(RatingScale.fill) : nil) ?? PolarColors.titleFill,
                    in: shape
                )
                .overlay(
                    shape.strokeBorder(
                        colorScheme == .light || !isRated ? PolarColors.hairline : .clear,
                        lineWidth: 0.75
                    )
                )
        }
        .buttonStyle(PosterPressStyle())
        .disabled(!cell.released)
        .opacity(cell.released ? 1 : 0.45)
        .hoverEffect(.highlight)
        .contextMenu {
            if cell.released {
                Button {
                    onOpen(cell.episode)
                } label: {
                    Label(
                        PolarL10n.format(
                            "apple_detail.playSeasonEpisode",
                            defaultValue: "Play S%1$lld E%2$lld",
                            Int64(cell.episode.season),
                            Int64(cell.episode.episode)
                        ),
                        systemImage: "play.fill"
                    )
                }
            }
        } preview: {
            VStack(alignment: .leading, spacing: 6) {
                PolarImage(url: cell.episode.thumbnail, maxPixelSize: 600)
                    .frame(width: 280, height: 158)
                    .clipped()
                Text("S\(cell.episode.season) E\(cell.episode.episode) · \(epTitle)")
                    .polarText(.headline)
                    .monospacedDigit()
                    .foregroundStyle(PolarColors.ink)
                    .padding(.horizontal, 12)
                Text(
                    cell.released
                        ? (cell.rating.map { "★ \(RatingScale.format($0))" }
                            ?? PolarL10n.string("apple_detail.noRating", defaultValue: "No rating"))
                        : PolarL10n.string("apple_detail.notOutYet", defaultValue: "Not out yet")
                )
                    .font(.polar(14, weight: .medium, relativeTo: .subheadline).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
                    .padding(.horizontal, 12)
                    .padding(.bottom, 12)
            }
            .frame(width: 280)
            .background(PolarColors.surface)
        }
        .accessibilityLabel(
            PolarL10n.format(
                "apple_detail.episodeRatingCellAccessibility",
                defaultValue: "Season %1$lld, Episode %2$lld, %3$@, %4$@",
                Int64(cell.episode.season),
                Int64(cell.episode.episode),
                epTitle,
                a11ySuffix
            )
        )
    }
}

/// The Grid: a column per season and a row per episode (or, turned, a row per season), averages at the end.
private struct RatingsGridView: View {
    let grid: RatingGridModel
    let horizontal: Bool
    let onOpen: (Episode) -> Void
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        GeometryReader { geo in
            ScrollView([.horizontal, .vertical], showsIndicators: false) {
                LazyVStack(alignment: .leading, spacing: 4) {
                    if horizontal {
                        LazyHStack(spacing: 4) {
                            label("").frame(width: 36)
                            ForEach(0..<grid.columns, id: \.self) { c in label("E\(c + 1)").frame(width: 46) }
                            label(PolarL10n.string("apple_detail.averageColumnHeader", defaultValue: "AVG.")).frame(width: 46)
                        }
                        ForEach(grid.rows) { row in
                            LazyHStack(spacing: 4) {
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
                            .frame(height: 36)
                        }
                    } else {
                        LazyHStack(spacing: 4) {
                            label("").frame(width: 36)
                            ForEach(grid.rows) { row in label("S\(row.season)").frame(width: 46) }
                        }
                        ForEach(0..<grid.columns, id: \.self) { r in
                            LazyHStack(spacing: 4) {
                                label("E\(r + 1)").frame(width: 36, alignment: .trailing)
                                ForEach(grid.rows) { row in
                                    if r < row.cells.count {
                                        RatingCellView(cell: row.cells[r], onOpen: onOpen)
                                    } else {
                                        Color.clear.frame(width: 46, height: 36)
                                    }
                                }
                            }
                            .frame(height: 36)
                        }
                        LazyHStack(spacing: 4) {
                            label(PolarL10n.string("apple_detail.averageColumnHeader", defaultValue: "AVG.")).frame(width: 36, alignment: .trailing)
                            ForEach(grid.rows) { row in average(row.average) }
                        }
                        .frame(height: 36)
                        .padding(.top, 6)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 6)
                .frame(minWidth: geo.size.width, alignment: .center)
            }
            .polarImmediateScrollTouches()
        }
    }

    private func label(_ text: String) -> some View {
        Text(text)
            .font(.polar(11, weight: .semibold, relativeTo: .caption2).monospacedDigit())
            .foregroundStyle(PolarColors.inkSecondary)
    }

    @ViewBuilder
    private func average(_ avg: Double?) -> some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.iconTile, style: .continuous)
        if let avg {
            Text(RatingScale.format(avg))
                .font(.polar(13, weight: .heavy, relativeTo: .caption).monospacedDigit())
                .foregroundStyle(PolarColors.ink)
                .frame(width: 46, height: 36)
                .background(RatingScale.fill(avg).opacity(colorScheme == .light ? 0.14 : 0.12), in: shape)
                .overlay(shape.strokeBorder(RatingScale.border(avg), lineWidth: 1.6))
                .accessibilityLabel(
                    PolarL10n.format("apple_detail.seasonAverageAccessibility", defaultValue: "Season average %1$@ out of 10", RatingScale.format(avg))
                )
        } else {
            Text("–")
                .font(.polar(13, weight: .semibold, relativeTo: .caption).monospacedDigit())
                .foregroundStyle(PolarColors.inkTertiary)
                .frame(width: 46, height: 36)
                .accessibilityLabel(PolarL10n.string("apple_detail.noSeasonAverageAccessibility", defaultValue: "No season average"))
        }
    }
}

/// Wrapped: each season's episodes as tiles that wrap, the number and title on top, the rating large beneath.
private struct RatingsWrappedView: View {
    let grid: RatingGridModel
    let onOpen: (Episode) -> Void
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        ScrollView(showsIndicators: false) {
            LazyVStack(alignment: .leading, spacing: 22) {
                ForEach(grid.rows) { row in
                    let releasedCells = row.releasedCells
                    if !releasedCells.isEmpty {
                        VStack(alignment: .leading, spacing: 10) {
                            HStack(spacing: 8) {
                                Text(L10n.Media.seasonNumber(season: Int(row.season)))
                                    .polarText(.section)
                                    .monospacedDigit()
                                    .foregroundStyle(PolarColors.ink)
                                if let avg = row.average { SeasonAverageBadge(value: avg) }
                            }
                            LazyVGrid(columns: [GridItem(.adaptive(minimum: 104), spacing: 8)], spacing: 8) {
                                ForEach(releasedCells) { cell in
                                    tile(cell)
                                }
                            }
                        }
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 12)
        }
        .polarImmediateScrollTouches()
    }

    private func tile(_ cell: RatingGridModel.Cell) -> some View {
        let epTitle = cell.episode.title.isEmpty
            ? L10n.Media.episodeNumber(episode: Int(cell.episode.episode))
            : cell.episode.title
        let ink = cell.rating.map(RatingScale.ink) ?? PolarColors.ink
        let shape = RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
        let ratingSpoken = cell.rating.map {
            PolarL10n.format("apple_detail.ratedOutOfTen", defaultValue: "rated %1$@ out of 10", RatingScale.format($0))
        } ?? PolarL10n.string("apple_detail.noRatingLower", defaultValue: "no rating")

        return Button {
            PolarHaptics.impact(.light)
            onOpen(cell.episode)
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 4) {
                    Text("E\(cell.episode.episode)")
                        .font(.polar(11, weight: .bold, relativeTo: .caption2).monospacedDigit())
                    Text(epTitle)
                        .font(.polar(11, weight: .medium, relativeTo: .caption2))
                        .lineLimit(1)
                        .opacity(0.84)
                }
                Text(cell.rating.map(RatingScale.format) ?? "–")
                    .font(.polar(24, weight: .heavy, relativeTo: .title2).monospacedDigit())
            }
            .foregroundStyle(ink)
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(cell.rating.map(RatingScale.fill) ?? PolarColors.titleCard, in: shape)
            .overlay(
                shape.strokeBorder(
                    colorScheme == .light || cell.rating == nil ? PolarColors.hairline : .clear,
                    lineWidth: 0.75
                )
            )
        }
        .buttonStyle(PosterPressStyle())
        .hoverEffect(.highlight)
        .accessibilityLabel(
            PolarL10n.format(
                "apple_detail.episodeRatingCellAccessibility",
                defaultValue: "Season %1$lld, Episode %2$lld, %3$@, %4$@",
                Int64(cell.episode.season),
                Int64(cell.episode.episode),
                epTitle,
                ratingSpoken
            )
        )
    }
}

private struct SeasonAverageBadge: View {
    let value: Double
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        Text(RatingScale.format(value))
            .font(.polar(12, weight: .bold, relativeTo: .caption).monospacedDigit())
            .foregroundStyle(RatingScale.ink(value))
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .background(RatingScale.fill(value), in: Capsule())
            .overlay(Capsule().strokeBorder(colorScheme == .light ? PolarColors.hairline : .clear, lineWidth: 0.75))
    }
}

/// Every rated episode along the show (or each season's average): a smooth line through dots coloured by
/// rating, seasons as alternating bands, and (episodes only) a moving-average trendline in the accent. Touching
/// the chart names the nearest point; its name opens the episode.
private struct RatingsTimelineView: View {
    let grid: RatingGridModel
    let onOpen: (Episode) -> Void

    @Environment(\.polarAccent) private var accent
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @State private var bySeasons = false
    @State private var showTrend = true
    @State private var selected: Int?

    private var isCompactHeight: Bool { verticalSizeClass == .compact }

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
                Point(
                    x: i,
                    rating: pair.1,
                    season: pair.0.season,
                    label: PolarL10n.format(
                        "apple_detail.seasonAverageTimelineLabel",
                        defaultValue: "Season %1$lld · average %2$@",
                        Int64(pair.0.season),
                        RatingScale.format(pair.1)
                    ),
                    episode: nil
                )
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

        ScrollView(showsIndicators: false) {
            VStack(alignment: .leading, spacing: isCompactHeight ? 8 : 12) {
                HStack {
                    Picker(PolarL10n.string("apple_detail.timelinePointsPicker", defaultValue: "Points"), selection: $bySeasons) {
                        Text(L10n.Detail.episodes).tag(false)
                        Text(PolarL10n.string("apple_detail.seasonsTab", defaultValue: "Seasons")).tag(true)
                    }
                    .pickerStyle(.segmented)
                    .frame(maxWidth: 220)
                    Spacer()
                    if !bySeasons {
                        Toggle(PolarL10n.string("apple_detail.trendline", defaultValue: "Trendline"), isOn: $showTrend)
                            .font(.polar(14, weight: .medium, relativeTo: .subheadline))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .tint(accent)
                            .fixedSize()
                    }
                }
                .padding(.horizontal, 16)

                if pts.isEmpty {
                    Text(PolarL10n.string("apple_detail.noRatedEpisodesChart", defaultValue: "No rated episodes to chart yet."))
                        .polarText(.meta)
                        .foregroundStyle(PolarColors.inkTertiary)
                        .frame(maxWidth: .infinity, minHeight: isCompactHeight ? 140 : 200)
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
                                .foregroundStyle(PolarColors.fill2)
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
                                            .font(.polar(10, weight: .bold, relativeTo: .caption2).monospacedDigit())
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
                                AxisValueLabel {
                                    Text("S\(band.season)")
                                        .font(.polar(10, weight: .medium, relativeTo: .caption2).monospacedDigit())
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                            }
                        }
                    }
                    .chartYAxis {
                        AxisMarks(position: .leading, values: .stride(by: 1)) { value in
                            AxisGridLine().foregroundStyle(PolarColors.hairline)
                            if let score = value.as(Int.self) {
                                AxisValueLabel {
                                    Text("\(score)")
                                        .font(.polar(10, weight: .medium, relativeTo: .caption2).monospacedDigit())
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                            }
                        }
                    }
                    .chartXSelection(value: $selected)
                    .sensoryFeedback(.selection, trigger: selected)
                    .frame(height: isCompactHeight ? 160 : 260)
                    .padding(.horizontal, 16)

                    Group {
                        if let selected, let p = pts.first(where: { $0.x == selected }) {
                            let pillContent = HStack(spacing: 8) {
                                Circle()
                                    .fill(RatingScale.fill(p.rating))
                                    .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                                    .frame(width: 10, height: 10)
                                Text(p.label)
                                    .font(.polar(14, weight: .semibold, relativeTo: .subheadline).monospacedDigit())
                                    .foregroundStyle(PolarColors.ink)
                                    .lineLimit(1)
                                if p.episode != nil {
                                    Image(systemName: "play.fill")
                                        .font(.polar(11, weight: .semibold, relativeTo: .caption2))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                            }
                            .padding(.horizontal, 16)
                            .frame(minHeight: isCompactHeight ? 34 : 44)
                            .background(PolarColors.titleCard, in: Capsule())
                            .overlay(Capsule().strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.75))

                            if let episode = p.episode {
                                Button {
                                    PolarHaptics.impact(.light)
                                    onOpen(episode)
                                } label: {
                                    pillContent
                                }
                                .buttonStyle(PolarPressStyle())
                            } else {
                                pillContent
                                    .accessibilityElement(children: .combine)
                                    .accessibilityLabel(p.label)
                            }
                        } else {
                            Text(PolarL10n.string("apple_detail.touchOrDragChartHint", defaultValue: "Touch or drag on the chart to inspect an episode."))
                                .polarText(.caption)
                                .foregroundStyle(PolarColors.inkTertiary)
                                .frame(minHeight: isCompactHeight ? 32 : 44)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 16)
                }
            }
            .padding(.bottom, isCompactHeight ? 6 : 12)
        }
        .polarImmediateScrollTouches()
        .onChange(of: bySeasons) { _, _ in
            PolarHaptics.selection()
            selected = nil
        }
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

        var localizedLabel: String {
            switch self {
            case .episode: PolarL10n.string("apple_detail.episode", defaultValue: "Episode")
            case .highest: PolarL10n.string("apple_detail.sortHighest", defaultValue: "Highest")
            case .lowest: PolarL10n.string("apple_detail.sortLowest", defaultValue: "Lowest")
            }
        }
    }

    let grid: RatingGridModel
    let onOpen: (Episode) -> Void
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.polarL10n) private var polarL10n
    @State private var season: UInt32?
    @State private var sortMode: SortMode = .episode

    private func sortedCells(_ cells: [RatingGridModel.Cell]) -> [RatingGridModel.Cell] {
        switch sortMode {
        case .episode:
            return cells
        case .highest:
            return cells.sorted { a, b in
                let ra = a.released ? a.rating : nil
                let rb = b.released ? b.rating : nil
                switch (ra, rb) {
                case let (aScore?, bScore?): return aScore != bScore ? aScore > bScore : a.episode.episode < b.episode.episode
                case (_?, nil): return true
                case (nil, _?): return false
                case (nil, nil): return a.episode.episode < b.episode.episode
                }
            }
        case .lowest:
            return cells.sorted { a, b in
                let ra = a.released ? a.rating : nil
                let rb = b.released ? b.rating : nil
                switch (ra, rb) {
                case let (aScore?, bScore?): return aScore != bScore ? aScore < bScore : a.episode.episode < b.episode.episode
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
                            guard r.season != row?.season else { return }
                            PolarHaptics.selection()
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) {
                                season = r.season
                            }
                        } label: {
                            let seasonTitle = L10n.Media.seasonNumber(season: Int(r.season))
                            if r.season == row?.season {
                                Label(seasonTitle, systemImage: "checkmark")
                            } else {
                                Text(seasonTitle)
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Text(L10n.Media.seasonNumber(season: Int(row?.season ?? 1)))
                            .polarText(.chip)
                            .monospacedDigit()
                        Image(systemName: "chevron.down")
                            .font(.polar(11, weight: .bold, relativeTo: .caption2))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                    .foregroundStyle(PolarColors.ink)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 38)
                    .background(PolarColors.titleFill, in: Capsule())
                    .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
                .accessibilityLabel(
                    PolarL10n.format(
                        "apple_detail.selectSeasonAccessibility",
                        defaultValue: "Select season, currently Season %1$lld",
                        Int64(row?.season ?? 1)
                    )
                )

                Menu {
                    ForEach(SortMode.allCases) { mode in
                        Button {
                            guard sortMode != mode else { return }
                            PolarHaptics.selection()
                            withAnimation(reduceMotion ? nil : PolarMotion.snappy) { sortMode = mode }
                        } label: {
                            if sortMode == mode {
                                Label(mode.localizedLabel, systemImage: "checkmark")
                            } else {
                                Text(mode.localizedLabel)
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "arrow.up.arrow.down")
                            .font(.polar(11, weight: .semibold, relativeTo: .caption2))
                        Text(sortMode.localizedLabel)
                            .font(.polar(13, weight: .semibold, relativeTo: .caption))
                    }
                    .foregroundStyle(sortMode == .episode ? PolarColors.inkSecondary : PolarColors.ink)
                    .padding(.horizontal, 12)
                    .frame(minHeight: 38)
                    .background(sortMode == .episode ? PolarColors.titleFill : PolarColors.fill4, in: Capsule())
                    .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
                .accessibilityLabel(
                    PolarL10n.format(
                        "apple_detail.sortEpisodesAccessibility",
                        defaultValue: "Sort episodes, currently %1$@",
                        sortMode.localizedLabel
                    )
                )

                Spacer()
                if let avg = row?.average {
                    HStack(spacing: 6) {
                        Text(PolarL10n.string("apple_detail.averageShort", defaultValue: "Avg"))
                            .polarText(.caption)
                            .foregroundStyle(PolarColors.inkSecondary)
                        SeasonAverageBadge(value: avg)
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel(
                        PolarL10n.format("apple_detail.seasonAverageAccessibility", defaultValue: "Season average %1$@ out of 10", RatingScale.format(avg))
                    )
                }
            }
            .padding(.horizontal, 16)

            ScrollView(showsIndicators: false) {
                LazyVStack(spacing: 6) {
                    ForEach(displayed) { cell in
                        let epTitle = cell.episode.title.isEmpty
                            ? L10n.Media.episodeNumber(episode: Int(cell.episode.episode))
                            : cell.episode.title
                        let dateText = cell.released
                            ? ((cell.releaseDate ?? EpisodeState(cell.episode, progress: nil).releaseDate).map { " · \(EpisodeState.formatFullDate($0))" } ?? "")
                            : " · \(PolarL10n.string("apple_detail.notOutYet", defaultValue: "Not out yet"))"
                        let ratingSpoken = cell.released
                            ? (cell.rating.map { PolarL10n.format("apple_detail.ratedOutOfTen", defaultValue: "rated %1$@ out of 10", RatingScale.format($0)) }
                                ?? PolarL10n.string("apple_detail.noRatingLower", defaultValue: "no rating"))
                            : PolarL10n.string("apple_detail.notOutYetLower", defaultValue: "not out yet")
                        let votesLabel = cell.votes.map { formattedVotes($0) }
                        let rowShape = RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
                        let badgeShape = RoundedRectangle(cornerRadius: PolarRadii.iconTile, style: .continuous)

                        Button {
                            PolarHaptics.impact(.light)
                            onOpen(cell.episode)
                        } label: {
                            HStack(spacing: 12) {
                                Text(cell.released ? (cell.rating.map(RatingScale.format) ?? "–") : "·")
                                    .font(.polar(14, weight: .bold, relativeTo: .subheadline).monospacedDigit())
                                    .foregroundStyle(cell.released ? (cell.rating.map(RatingScale.ink) ?? PolarColors.inkTertiary) : PolarColors.inkTertiary.opacity(0.7))
                                    .frame(width: 44, height: 32)
                                    .background(
                                        (cell.released ? cell.rating.map(RatingScale.fill) : nil) ?? PolarColors.titleFill,
                                        in: badgeShape
                                    )
                                    .overlay(
                                        badgeShape.strokeBorder(
                                            colorScheme == .light || !cell.released || cell.rating == nil ? PolarColors.hairline : .clear,
                                            lineWidth: 0.75
                                        )
                                    )

                                VStack(alignment: .leading, spacing: 2) {
                                    Text(epTitle)
                                        .polarText(.headline)
                                        .foregroundStyle(cell.released ? PolarColors.ink : PolarColors.inkSecondary)
                                        .lineLimit(1)
                                    Text("\(L10n.Media.episodeNumber(episode: Int(cell.episode.episode)))\(dateText)")
                                        .font(.polar(12, weight: .medium, relativeTo: .caption).monospacedDigit())
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .lineLimit(1)
                                }

                                Spacer(minLength: 6)

                                if let votesLabel {
                                    Text(votesLabel)
                                        .font(.polar(12, weight: .regular, relativeTo: .caption).monospacedDigit())
                                        .foregroundStyle(PolarColors.inkTertiary)
                                }
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 10)
                            .frame(minHeight: 54)
                            .background(PolarColors.titleCard, in: rowShape)
                            .overlay(rowShape.strokeBorder(PolarColors.hairline, lineWidth: 0.5))
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(!cell.released)
                        .opacity(cell.released ? 1 : 0.65)
                        .hoverEffect(.highlight)
                        .accessibilityLabel(
                            votesLabel.map {
                                PolarL10n.format(
                                    "apple_detail.episodeRatingCellVotesAccessibility",
                                    defaultValue: "Season %1$lld, Episode %2$lld, %3$@, %4$@, %5$@",
                                    Int64(cell.episode.season),
                                    Int64(cell.episode.episode),
                                    epTitle,
                                    ratingSpoken,
                                    $0
                                )
                            } ?? PolarL10n.format(
                                "apple_detail.episodeRatingCellAccessibility",
                                defaultValue: "Season %1$lld, Episode %2$lld, %3$@, %4$@",
                                Int64(cell.episode.season),
                                Int64(cell.episode.episode),
                                epTitle,
                                ratingSpoken
                            )
                        )
                    }
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 12)
            }
            .polarImmediateScrollTouches()
        }
    }

    private func formattedVotes(_ v: UInt64) -> String {
        if v < 1_000 {
            return PolarL10n.format("apple_detail.votesCount", defaultValue: "%1$lld votes", Int64(v))
        }
        let compact = Double(v).formatted(
            .number
                .notation(.compactName)
                .precision(.fractionLength(0 ... 1))
                .locale(polarL10n.locale)
        )
        return PolarL10n.format("apple_detail.votesCompact", defaultValue: "%1$@ votes", compact)
    }
}

@MainActor
private final class LiveDragOffsetTracker {
    var liveOffsetY: CGFloat = 0
}

private struct LiveVerticalOffsetModifier: ViewModifier, Animatable {
    var offsetY: CGFloat
    let tracker: LiveDragOffsetTracker

    nonisolated var animatableData: CGFloat {
        get { offsetY }
        set { offsetY = newValue }
    }

    func body(content: Content) -> some View {
        let _ = { tracker.liveOffsetY = offsetY }()
        content.offset(y: offsetY)
    }
}
