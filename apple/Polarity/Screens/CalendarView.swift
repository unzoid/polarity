import PolarKit
import SwiftUI

/// Upcoming & recently aired episodes for series in your Library and Continue Watching,
/// powered by `PolarClient.calendarEpisodes` with both an Agenda feed and interactive Month/Week grid.
struct CalendarView: View {
    enum Mode: String, CaseIterable, Identifiable {
        case upcoming = "Upcoming"
        case month = "Month"
        var id: String { rawValue }
    }

    @Bindable var model: AppModel
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarSpoilers) private var spoilers
    @Environment(\.motionReduced) private var reduceMotion

    @State private var mode: Mode = .upcoming
    @State private var upcomingEntries: [CalendarEntryInfo] = []
    @State private var allEntries: [CalendarEntryInfo] = []
    @State private var loadedUpcoming = false
    @State private var loadedAll = false
    @State private var loading = true
    @State private var didAutoScroll = false
    @State private var displayedMonth: Date = CalendarView.gregorianCalendar.startOfMonth(for: Date())
    @State private var selectedDateKey: String? = nil
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingVideoId: String?

    private struct DayGroup: Identifiable {
        let id: String
        let airDate: String
        let dayOffset: Int32
        let episodes: [CalendarEntryInfo]
    }

    /// Gregorian calendar preserving the user's timezone and localized first weekday so ISO `YYYY-MM-DD`
    /// air dates and month grids stay aligned even on Japanese, ROC, Islamic, or Buddhist device calendars.
    nonisolated static var gregorianCalendar: Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = .current
        cal.firstWeekday = Calendar.current.firstWeekday
        return cal
    }

    nonisolated static func isoMonthPrefix(for date: Date, calendar: Calendar = gregorianCalendar) -> String {
        var gregorian = Calendar(identifier: .gregorian)
        gregorian.timeZone = calendar.timeZone
        let comps = gregorian.dateComponents([.year, .month], from: date)
        return String(format: "%04d-%02d-", comps.year ?? 2026, comps.month ?? 1)
    }

    // Cached static formatters to avoid per-render allocations.
    private static let isoDateFormatter: DateFormatter = {
        let df = DateFormatter()
        df.calendar = Calendar(identifier: .gregorian)
        df.locale = Locale(identifier: "en_US_POSIX")
        df.dateFormat = "yyyy-MM-dd"
        return df
    }()

    private static let weekdayDateFormatter: DateFormatter = {
        let df = DateFormatter()
        df.calendar = Calendar(identifier: .gregorian)
        df.dateFormat = "EEEE, MMM d"
        return df
    }()

    private static let shortDateFormatter: DateFormatter = {
        let df = DateFormatter()
        df.calendar = Calendar(identifier: .gregorian)
        df.dateFormat = "MMM d"
        return df
    }()

    private static let monthYearFormatter: DateFormatter = {
        let df = DateFormatter()
        df.calendar = Calendar(identifier: .gregorian)
        df.dateFormat = "MMMM yyyy"
        return df
    }()

    private var trackedShowCount: Int {
        var ids = Set<String>()
        for item in model.library where item.kind == "series" { ids.insert(item.id) }
        for item in model.continueWatching where item.kind == "series" { ids.insert(item.metaId) }
        for item in model.watchHistory where item.kind == "series" { ids.insert(item.metaId) }
        return ids.count
    }

    private var activeEntries: [CalendarEntryInfo] {
        mode == .upcoming ? upcomingEntries : allEntries
    }

    private var upcomingGroups: [DayGroup] {
        groupByDay(upcomingEntries)
    }

    private var entriesByDateKey: [String: [CalendarEntryInfo]] {
        Dictionary(grouping: allEntries, by: \.airDate)
    }

    private var monthGroups: [DayGroup] {
        if let key = selectedDateKey {
            let eps = entriesByDateKey[key] ?? []
            guard let first = eps.first else { return [] }
            return [DayGroup(id: key, airDate: key, dayOffset: first.dayOffset, episodes: eps)]
        }
        let prefix = Self.isoMonthPrefix(for: displayedMonth)
        let inMonth = allEntries.filter { $0.airDate.hasPrefix(prefix) }
        return groupByDay(inMonth)
    }

    private var firstUpcomingIndex: Int? {
        upcomingGroups.firstIndex { $0.dayOffset >= 0 }
    }

    private var todayGroupId: String? {
        if let today = upcomingGroups.first(where: { $0.dayOffset == 0 }) {
            return today.id
        }
        return upcomingGroups.first(where: { $0.dayOffset > 0 })?.id
    }

    private var todayKey: String {
        Self.isoDateFormatter.string(from: Date())
    }

    private var isCurrentMonth: Bool {
        Self.gregorianCalendar.isDate(displayedMonth, equalTo: Date(), toGranularity: .month)
    }

    var body: some View {
        VStack(spacing: 0) {
            modeBar

            Group {
                if loading && activeEntries.isEmpty {
                    skeletonContent
                } else if trackedShowCount == 0 && activeEntries.isEmpty {
                    emptyNoShowsView
                } else if mode == .upcoming {
                    upcomingContent
                } else {
                    monthContent
                }
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Calendar")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                if mode == .month && (!isCurrentMonth || selectedDateKey != nil) {
                    Button("Today") {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            displayedMonth = Self.gregorianCalendar.startOfMonth(for: Date())
                            selectedDateKey = nil
                        }
                    }
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .task(id: mode) {
            await loadForMode(mode, force: false)
        }
        .fullScreenCover(item: $quickPlayRequest, onDismiss: {
            if openSettingsAfterSourcesDismiss {
                openSettingsAfterSourcesDismiss = false
                model.showingSettings = true
            }
        }) { request in
            SourcesOverlayView(
                request: request,
                model: model,
                onRequestSettings: { openSettingsAfterSourcesDismiss = true }
            )
        }
    }

    // MARK: Mode Picker

    private var modeBar: some View {
        Picker("View", selection: $mode) {
            ForEach(Mode.allCases) { m in
                Text(m.rawValue).tag(m)
            }
        }
        .pickerStyle(.segmented)
        .padding(.horizontal, PolarSpacing.md)
        .padding(.vertical, PolarSpacing.xs)
        .sensoryFeedback(.selection, trigger: mode)
    }

    // MARK: Upcoming Agenda Feed

    @ViewBuilder
    private var upcomingContent: some View {
        if upcomingGroups.isEmpty {
            PolarEmptyState(
                icon: "calendar.badge.clock",
                title: "Nothing Scheduled Yet",
                message: "Nothing aired in the last week, and nothing's scheduled in the next 90 days for your \(trackedShowCount) \(trackedShowCount == 1 ? "show" : "shows").",
                actionTitle: "Browse All Dates",
                actionIcon: "calendar",
                action: {
                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                        mode = .month
                    }
                }
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: PolarSpacing.md) {
                        HStack {
                            Text("New episodes of the shows in your library and the ones you watch.")
                                .font(.polar(.footnote))
                                .foregroundStyle(PolarColors.inkSecondary)
                            Spacer()
                            if let targetId = todayGroupId {
                                Button("Today") {
                                    withAnimation(reduceMotion ? nil : PolarMotion.gentle) {
                                        proxy.scrollTo(targetId, anchor: .top)
                                    }
                                }
                                .font(.polar(.caption, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .padding(.horizontal, 12)
                                .padding(.vertical, 7)
                                .background(PolarColors.surfaceElevated, in: Capsule())
                                .overlay(Capsule().strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.75))
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                            }
                        }
                        .padding(.horizontal, PolarSpacing.md)
                        .padding(.top, PolarSpacing.xxs)

                        ForEach(Array(upcomingGroups.enumerated()), id: \.element.id) { index, group in
                            VStack(alignment: .leading, spacing: PolarSpacing.xs) {
                                if index == firstUpcomingIndex && index > 0 && group.dayOffset > 0 {
                                    HStack(spacing: 8) {
                                        Rectangle()
                                            .fill(PolarColors.hairlineStrong)
                                            .frame(height: 1)
                                        Text("COMING UP")
                                            .font(.polar(.caption2, weight: .bold))
                                            .tracking(1.1)
                                            .foregroundStyle(PolarColors.inkSecondary)
                                        Rectangle()
                                            .fill(PolarColors.hairlineStrong)
                                            .frame(height: 1)
                                    }
                                    .padding(.horizontal, PolarSpacing.md)
                                    .padding(.vertical, 4)
                                }

                                daySectionView(group)
                            }
                            .id(group.id)
                        }
                    }
                    .padding(.bottom, PolarSpacing.xl)
                }
                .refreshable {
                    await loadForMode(.upcoming, force: true)
                }
                .onAppear {
                    guard !didAutoScroll, let target = todayGroupId,
                          let targetIdx = upcomingGroups.firstIndex(where: { $0.id == target }),
                          targetIdx > 0 else { return }
                    didAutoScroll = true
                    DispatchQueue.main.async {
                        proxy.scrollTo(target, anchor: .top)
                    }
                }
            }
        }
    }

    // MARK: Interactive Month / Week Calendar

    private var monthContent: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: PolarSpacing.md) {
                monthGridCard
                    .padding(.horizontal, PolarSpacing.md)
                    .padding(.top, PolarSpacing.xxs)

                if let selectedKey = selectedDateKey {
                    HStack {
                        Text(formattedDateTitle(selectedKey))
                            .font(.polar(.subheadline, weight: .bold))
                            .foregroundStyle(PolarColors.ink)
                        Spacer()
                        Button("Show Whole Month") {
                            withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                selectedDateKey = nil
                            }
                        }
                        .font(.polar(.caption, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .padding(.horizontal, PolarSpacing.md)
                }

                if monthGroups.isEmpty {
                    VStack(spacing: 8) {
                        Image(systemName: "calendar")
                            .font(.polar(26))
                            .foregroundStyle(PolarColors.inkTertiary)
                        Text(selectedDateKey != nil ? "No episodes air on this date." : "No episodes scheduled in \(Self.monthYearFormatter.string(from: displayedMonth)).")
                            .font(.polar(.subheadline))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 36)
                    .padding(.horizontal, PolarSpacing.md)
                } else {
                    LazyVStack(alignment: .leading, spacing: PolarSpacing.md) {
                        ForEach(monthGroups) { group in
                            daySectionView(group)
                        }
                    }
                }
            }
            .padding(.bottom, PolarSpacing.xl)
        }
        .refreshable {
            await loadForMode(.month, force: true)
        }
    }

    private var monthGridCard: some View {
        let cal = Self.gregorianCalendar
        let days = cal.monthGridDates(for: displayedMonth)
        let symbols = cal.orderedVeryShortWeekdaySymbols

        return VStack(spacing: 12) {
            HStack {
                Button {
                    shiftMonth(by: -1)
                } label: {
                    Image(systemName: "chevron.left")
                        .font(.polar(.subheadline, weight: .bold))
                        .foregroundStyle(PolarColors.ink)
                        .frame(width: 44, height: 44)
                        .background(PolarColors.surfaceElevated, in: Circle())
                        .contentShape(Circle())
                }
                .buttonStyle(PolarPressStyle())
                .accessibilityLabel("Previous month")

                Spacer()

                Text(Self.monthYearFormatter.string(from: displayedMonth))
                    .font(.polar(.headline, weight: .bold))
                    .foregroundStyle(PolarColors.ink)

                Spacer()

                Button {
                    shiftMonth(by: 1)
                } label: {
                    Image(systemName: "chevron.right")
                        .font(.polar(.subheadline, weight: .bold))
                        .foregroundStyle(PolarColors.ink)
                        .frame(width: 44, height: 44)
                        .background(PolarColors.surfaceElevated, in: Circle())
                        .contentShape(Circle())
                }
                .buttonStyle(PolarPressStyle())
                .accessibilityLabel("Next month")
            }

            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 4), count: 7), spacing: 6) {
                ForEach(Array(symbols.enumerated()), id: \.offset) { _, sym in
                    Text(sym)
                        .font(.polar(.caption2, weight: .bold))
                        .foregroundStyle(PolarColors.inkTertiary)
                        .frame(maxWidth: .infinity)
                }

                ForEach(days, id: \.self) { date in
                    let key = Self.isoDateFormatter.string(from: date)
                    let inMonth = cal.isDate(date, equalTo: displayedMonth, toGranularity: .month)
                    let isToday = key == todayKey
                    let isSelected = key == selectedDateKey
                    let epCount = entriesByDateKey[key]?.count ?? 0

                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            selectedDateKey = (selectedDateKey == key) ? nil : key
                        }
                    } label: {
                        VStack(spacing: 3) {
                            Text("\(cal.component(.day, from: date))")
                                .font(.polar(.subheadline, weight: (isToday || isSelected) ? .bold : .medium).monospacedDigit())
                                .foregroundStyle(
                                    isSelected ? PolarColors.pillInk
                                        : isToday ? PolarColors.ink
                                        : inMonth ? PolarColors.ink : PolarColors.inkTertiary.opacity(0.45)
                                )
                                .frame(width: 34, height: 34)
                                .background {
                                    if isSelected {
                                        Circle().fill(PolarColors.pillLight)
                                    } else if isToday {
                                        Circle().strokeBorder(PolarColors.ink.opacity(0.6), lineWidth: 1.5)
                                    }
                                }

                            Circle()
                                .fill(epCount > 0 ? PolarColors.ink.opacity(0.72) : Color.clear)
                                .frame(width: 5, height: 5)
                        }
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(formattedDateTitle(key))\(epCount > 0 ? ", \(epCount) \(epCount == 1 ? "episode" : "episodes")" : "")")
                    .accessibilityAddTraits(isSelected ? .isSelected : [])
                }
            }
        }
        .padding(14)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
    }

    // MARK: Day Section & Episode Row

    private func daySectionView(_ group: DayGroup) -> some View {
        let isToday = group.dayOffset == 0
        let isPast = group.dayOffset < 0

        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                HStack(spacing: 6) {
                    if isToday {
                        Circle()
                            .fill(PolarColors.ink)
                            .frame(width: 7, height: 7)
                    }
                    Text(dayHeaderTitle(group))
                        .font(.polar(.headline, weight: .bold))
                        .foregroundStyle(isPast ? PolarColors.inkSecondary : PolarColors.ink)
                }
                Spacer()
                Text(shortFormattedDate(group.airDate))
                    .font(.polar(.caption, weight: .medium).monospacedDigit())
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            .padding(.horizontal, PolarSpacing.md)

            VStack(spacing: 8) {
                ForEach(group.episodes, id: \.videoId) { entry in
                    CalendarEpisodeRow(
                        entry: entry,
                        model: model,
                        blurThumbnail: spoilers.blurStills && entry.dayOffset <= 0,
                        isLaunching: quickPlayingVideoId == entry.videoId,
                        onPlay: {
                            Task { await quickPlayEpisode(entry) }
                        }
                    )
                }
            }
            .padding(.horizontal, PolarSpacing.md)
        }
        .opacity(isPast ? 0.82 : 1.0)
    }

    // MARK: Skeleton & Empty States

    private var skeletonContent: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: PolarSpacing.lg) {
                ForEach(0..<3, id: \.self) { _ in
                    VStack(alignment: .leading, spacing: 10) {
                        PolarSkeleton(cornerRadius: 6)
                            .frame(width: 130, height: 18)
                        ForEach(0..<2, id: \.self) { _ in
                            PolarSkeleton(cornerRadius: PolarRadii.card)
                                .frame(height: 80)
                        }
                    }
                }
            }
            .padding(PolarSpacing.md)
        }
    }

    private var emptyNoShowsView: some View {
        PolarEmptyState(
            icon: "calendar",
            title: "No Shows to Follow Yet",
            message: "Add series to your Watchlist or start watching a show to see their upcoming and recently aired episodes here.",
            actionTitle: "Discover Shows",
            actionIcon: "square.grid.2x2.fill",
            action: {
                model.selectedTab = .discover
            }
        )
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: Actions & Formatting Helpers

    private func shiftMonth(by delta: Int) {
        let cal = Self.gregorianCalendar
        if let next = cal.date(byAdding: .month, value: delta, to: displayedMonth) {
            withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                displayedMonth = cal.startOfMonth(for: next)
                selectedDateKey = nil
            }
        }
    }

    private func quickPlayEpisode(_ entry: CalendarEntryInfo) async {
        guard quickPlayingVideoId == nil else { return }
        quickPlayingVideoId = entry.videoId
        defer { quickPlayingVideoId = nil }

        let showCard = Card(
            id: entry.showId,
            kind: "series",
            name: entry.showName,
            poster: entry.showPoster,
            background: entry.showBackground,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
        let meta = try? await model.client?.meta(kind: "series", id: entry.showId)
        let episodes = meta?.episodes ?? []
        let existingResume = model.continueWatching.first { $0.videoId == entry.videoId }
        let resumeAt = existingResume?.position ?? 0
        let runtimeSec = (existingResume?.duration ?? 0) > 0
            ? existingResume?.duration
            : polarParseRuntimeSeconds(meta?.runtime)
        let code = "S\(entry.season):E\(entry.episode)"
        quickPlayRequest = SourceSheetRequest(
            card: showCard,
            videoId: entry.videoId,
            subtitle: entry.episodeTitle.flatMap { $0.isEmpty ? nil : "\(code) · \($0)" } ?? code,
            season: entry.season,
            episode: entry.episode,
            episodeTitle: entry.episodeTitle,
            resumeAt: resumeAt,
            runtimeSec: runtimeSec,
            episodes: episodes,
            autoStart: model.settings.autoPickSource || resumeAt > 0
        )
    }

    private func groupByDay(_ list: [CalendarEntryInfo]) -> [DayGroup] {
        var groups: [DayGroup] = []
        for entry in list {
            if let last = groups.last, last.airDate == entry.airDate {
                groups[groups.count - 1] = DayGroup(
                    id: last.id,
                    airDate: last.airDate,
                    dayOffset: last.dayOffset,
                    episodes: last.episodes + [entry]
                )
            } else {
                groups.append(DayGroup(id: entry.airDate, airDate: entry.airDate, dayOffset: entry.dayOffset, episodes: [entry]))
            }
        }
        return groups
    }

    private func dayHeaderTitle(_ group: DayGroup) -> String {
        switch group.dayOffset {
        case 0: return "Today"
        case 1: return "Tomorrow"
        case -1: return "Yesterday"
        default:
            if let d = Self.isoDateFormatter.date(from: group.airDate) {
                return Self.weekdayDateFormatter.string(from: d)
            }
            return group.airDate
        }
    }

    private func shortFormattedDate(_ airDate: String) -> String {
        if let d = Self.isoDateFormatter.date(from: airDate) {
            return Self.shortDateFormatter.string(from: d)
        }
        return airDate
    }

    private func formattedDateTitle(_ airDate: String) -> String {
        if airDate == todayKey { return "Today" }
        if let d = Self.isoDateFormatter.date(from: airDate) {
            return Self.weekdayDateFormatter.string(from: d)
        }
        return airDate
    }

    private func loadForMode(_ target: Mode, force: Bool) async {
        guard let client = model.client else { return }
        switch target {
        case .upcoming:
            if loadedUpcoming && !force { return }
            loading = true
            upcomingEntries = await client.calendarEpisodes(includeAll: false)
            loadedUpcoming = true
            loading = false
        case .month:
            if loadedAll && !force { return }
            loading = true
            allEntries = await client.calendarEpisodes(includeAll: true)
            loadedAll = true
            loading = false
        }
    }
}

// MARK: - Calendar Episode Row

private struct CalendarEpisodeRow: View {
    let entry: CalendarEntryInfo
    @Bindable var model: AppModel
    let blurThumbnail: Bool
    let isLaunching: Bool
    let onPlay: () -> Void

    @Environment(\.titleDrawer) private var drawer

    private var showCard: Card {
        Card(
            id: entry.showId,
            kind: "series",
            name: entry.showName,
            poster: entry.showPoster,
            background: entry.showBackground,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
    }

    private var isAired: Bool {
        entry.dayOffset <= 0
    }

    private var episodeCodeText: String {
        "S\(entry.season) E\(entry.episode)"
    }

    private var episodeSubtitle: String {
        if let title = entry.episodeTitle, !title.isEmpty,
           title.caseInsensitiveCompare("Episode \(entry.episode)") != .orderedSame {
            return title
        }
        return "Season \(entry.season), Episode \(entry.episode)"
    }

    private var statusBadge: String {
        switch entry.dayOffset {
        case ..<0: return "Aired"
        case 0: return "Today"
        case 1: return "Tomorrow"
        default: return "In \(entry.dayOffset)d"
        }
    }

    private var artURL: String? {
        (isAired ? entry.thumbnail : nil) ?? entry.showBackground ?? entry.showPoster
    }

    var body: some View {
        HStack(spacing: 12) {
            rowTrigger {
                HStack(spacing: 12) {
                    ZStack(alignment: .bottomLeading) {
                        PolarImage(url: artURL, maxPixelSize: 320)
                            .frame(width: 108, height: 62)
                            .blur(radius: blurThumbnail ? 10 : 0)
                            .clipped()

                        Text(episodeCodeText)
                            .font(.polar(10, weight: .bold).monospacedDigit())
                            .foregroundStyle(.white)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(Color.black.opacity(0.72), in: RoundedRectangle(cornerRadius: 4, style: .continuous))
                            .padding(5)
                    }
                    .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                    )

                    VStack(alignment: .leading, spacing: 3) {
                        HStack(spacing: 6) {
                            Text(entry.showName)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                            Spacer(minLength: 4)
                            Text(statusBadge)
                                .font(.polar(.caption2, weight: .semibold).monospacedDigit())
                                .foregroundStyle(entry.dayOffset == 0 ? PolarColors.pillInk : PolarColors.inkSecondary)
                                .padding(.horizontal, 7)
                                .padding(.vertical, 2)
                                .background(
                                    (entry.dayOffset == 0 ? PolarColors.pillLight : PolarColors.surfaceElevated),
                                    in: Capsule()
                                )
                        }

                        Text(episodeSubtitle)
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(2)
                    }
                }
            }

            if isAired {
                Button(action: onPlay) {
                    Group {
                        if isLaunching {
                            ProgressView()
                                .controlSize(.small)
                        } else {
                            Image(systemName: "play.fill")
                                .font(.polar(13, weight: .bold))
                                .offset(x: 1)
                        }
                    }
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: 44, height: 44)
                    .background(PolarColors.surfaceElevated, in: Circle())
                    .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                    .contentShape(Circle())
                }
                .buttonStyle(PosterPressStyle())
                .disabled(isLaunching)
                .accessibilityLabel("Play \(entry.showName) \(episodeCodeText)")
            }
        }
        .padding(10)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                .strokeBorder(
                    entry.dayOffset == 0 ? PolarColors.hairlineStrong : PolarColors.hairline,
                    lineWidth: entry.dayOffset == 0 ? 1 : 0.5
                )
        )
        .contextMenu {
            if isAired {
                Button(action: onPlay) {
                    Label("Play \(episodeCodeText)", systemImage: "play.fill")
                }
                Button {
                    let resume = Resume(
                        metaId: entry.showId,
                        videoId: entry.videoId,
                        kind: "series",
                        name: entry.showName,
                        poster: entry.showPoster,
                        background: entry.showBackground,
                        season: entry.season,
                        episode: entry.episode,
                        episodeTitle: entry.episodeTitle,
                        position: 1,
                        duration: 1,
                        streamJson: "",
                        updatedAt: UInt64(Date().timeIntervalSince1970 * 1000)
                    )
                    model.markWatched(resume: resume)
                } label: {
                    Label("Mark \(episodeCodeText) as Watched", systemImage: "checkmark.circle")
                }
                Divider()
            }
            CardContextMenu(card: showCard, model: model)
        }
    }

    @ViewBuilder
    private func rowTrigger<Label: View>(@ViewBuilder content: @escaping () -> Label) -> some View {
        if drawer != nil {
            TitleDrawerButton(card: showCard, imageURL: artURL, cornerRadius: 9, label: content)
                .accessibilityLabel("\(entry.showName), \(episodeCodeText), \(episodeSubtitle), \(statusBadge)")
        } else {
            NavigationLink(value: showCard) {
                content()
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(entry.showName), \(episodeCodeText), \(episodeSubtitle), \(statusBadge)")
        }
    }
}

// MARK: - Calendar Date Helpers

private extension Calendar {
    func startOfMonth(for date: Date) -> Date {
        let comps = dateComponents([.year, .month], from: date)
        return self.date(from: comps) ?? date
    }

    var orderedVeryShortWeekdaySymbols: [String] {
        let syms = veryShortWeekdaySymbols
        let start = max(0, min(syms.count - 1, firstWeekday - 1))
        return Array(syms[start...]) + Array(syms[..<start])
    }

    func monthGridDates(for monthDate: Date) -> [Date] {
        let start = startOfMonth(for: monthDate)
        guard let range = range(of: .day, in: .month, for: start) else { return [] }
        let weekdayOfFirst = component(.weekday, from: start)
        let leadingPad = (weekdayOfFirst - firstWeekday + 7) % 7
        let totalDays = leadingPad + range.count
        let trailingPad = (7 - (totalDays % 7)) % 7
        let totalCells = totalDays + trailingPad
        return (0..<totalCells).compactMap { offset in
            date(byAdding: .day, value: offset - leadingPad, to: start)
        }
    }
}
