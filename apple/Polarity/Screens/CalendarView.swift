import Network
import PolarKit
import SwiftUI

/// Upcoming & recently aired episodes for series in My List and Continue Watching,
/// powered by `PolarClient.calendarEpisodes` with an Agenda feed, interactive Month grid,
/// iPad split layout, Viewing Limit enforcement, spoiler/watched awareness, and episode deep-links.
struct CalendarView: View {
    enum Mode: String, CaseIterable, Identifiable {
        case upcoming = "Upcoming"
        case month = "Month"
        var id: String { rawValue }

        var title: String {
            switch self {
            case .upcoming: L10n.Anime.upcoming
            case .month: PolarL10n.string("apple_library.calendarModeMonth", defaultValue: "Month")
            }
        }
    }

    @Bindable var model: AppModel
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarSpoilers) private var spoilers
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.layoutDirection) private var layoutDirection
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarToast) private var polarToast

    @State private var mode: Mode = .upcoming
    @State private var upcomingEntries: [CalendarEntryInfo] = []
    @State private var allEntries: [CalendarEntryInfo] = []
    @State private var loadedUpcoming = false
    @State private var loadedAll = false
    @State private var loading = true
    @State private var loadError: String?
    @State private var hiddenByViewingLimitCount = 0
    @State private var upcomingScrollEpoch = 0
    @State private var lastAutoScrolledKey: String?
    @State private var displayedMonth: Date = CalendarView.gregorianCalendar.startOfMonth(for: Date())
    @State private var selectedDateKey: String? = nil
    @State private var quickPlayRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourcesDismiss = false
    @State private var quickPlayingVideoId: String?
    @State private var networkMonitor = CalendarNetworkMonitor()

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

    /// Locale-aware Gregorian calendar bound to `PolarL10n.shared.locale` so weekday headers update live
    /// whenever the user changes Display Language.
    @MainActor
    private static var localizedGregorianCalendar: Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.locale = PolarL10n.shared.locale
        cal.timeZone = .current
        return cal
    }

    nonisolated static func isoMonthPrefix(for date: Date, calendar: Calendar = gregorianCalendar) -> String {
        var gregorian = Calendar(identifier: .gregorian)
        gregorian.timeZone = calendar.timeZone
        let comps = gregorian.dateComponents([.year, .month], from: date)
        return String(format: "%04d-%02d-", comps.year ?? 2026, comps.month ?? 1)
    }

    // Internal POSIX ISO-8601 date parser/key formatter (`yyyy-MM-dd`, never shown directly in UI).
    private static let isoDateFormatter: DateFormatter = {
        let df = DateFormatter()
        df.calendar = Calendar(identifier: .gregorian)
        df.locale = Locale(identifier: "en_US_POSIX")
        df.dateFormat = "yyyy-MM-dd"
        return df
    }()

    @MainActor
    private static func formatWeekdayMonthDay(_ date: Date) -> String {
        var style = Date.FormatStyle(locale: PolarL10n.shared.locale)
            .weekday(.wide)
            .month(.abbreviated)
            .day()
        style.calendar = Calendar(identifier: .gregorian)
        style.timeZone = .current
        return date.formatted(style)
    }

    @MainActor
    private static func formatShortMonthDay(_ date: Date) -> String {
        var style = Date.FormatStyle(locale: PolarL10n.shared.locale)
            .month(.abbreviated)
            .day()
        style.calendar = Calendar(identifier: .gregorian)
        style.timeZone = .current
        return date.formatted(style)
    }

    @MainActor
    private static func formatMonthYear(_ date: Date) -> String {
        var style = Date.FormatStyle(locale: PolarL10n.shared.locale)
            .month(.wide)
            .year()
        style.calendar = Calendar(identifier: .gregorian)
        style.timeZone = .current
        return date.formatted(style)
    }

    private var isRegular: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var isPhoneLandscape: Bool {
        verticalSizeClass == .compact
    }

    private var isSplitLayout: Bool {
        isRegular || isPhoneLandscape
    }

    private var gutter: CGFloat {
        isRegular ? 26 : PolarSpacing.md
    }

    private var trackedSeriesIDs: [String] {
        var seen = Set<String>()
        var ids: [String] = []
        for item in model.continueWatching where item.kind == "series" && seen.insert(item.metaId).inserted {
            ids.append(item.metaId)
        }
        for item in model.library where item.kind == "series" && seen.insert(item.id).inserted {
            ids.append(item.id)
        }
        for item in model.watchHistory where item.kind == "series" && seen.insert(item.metaId).inserted {
            ids.append(item.metaId)
        }
        return ids
    }

    private var trackedShowCount: Int {
        trackedSeriesIDs.count
    }

    private var watchedVideoIDs: Set<String> {
        var ids = Set<String>()
        for entry in model.watchHistory where entry.progressFraction >= PolarWatched.threshold {
            ids.insert(entry.videoId)
        }
        for entry in model.continueWatching where entry.progressFraction >= PolarWatched.threshold {
            ids.insert(entry.videoId)
        }
        return ids
    }

    private var inProgressByVideoID: [String: Resume] {
        var map: [String: Resume] = [:]
        for entry in model.continueWatching where entry.progressFraction > 0.02 && entry.progressFraction < PolarWatched.threshold {
            map[entry.videoId] = entry
        }
        return map
    }

    private var profileLoadKey: String {
        "\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)"
    }

    private var activeEntries: [CalendarEntryInfo] {
        if isSplitLayout {
            return selectedDateKey != nil || mode == .month ? allEntries : upcomingEntries
        }
        return mode == .upcoming ? upcomingEntries : allEntries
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

    private var remindersActive: Bool {
        model.notifications.permission == .granted
            && (model.notifications.episodesEnabled || model.notifications.seasonsEnabled)
    }

    var body: some View {
        Group {
            if isRegular {
                regularSplitBody
            } else {
                compactBody
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(L10n.Nav.calendar)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                if (mode == .month || isSplitLayout) && (!isCurrentMonth || selectedDateKey != nil) {
                    Button(PolarL10n.string("apple_library.today", defaultValue: "Today")) {
                        jumpToToday()
                    }
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .frame(minHeight: 44)
                }
            }

            ToolbarItem(placement: .topBarTrailing) {
                NavigationLink {
                    NotificationsSettingsView(model: model)
                } label: {
                    ZStack(alignment: .topTrailing) {
                        Image(systemName: remindersActive ? "bell.badge" : "bell")
                            .font(.polar(19, weight: .regular, relativeTo: .body))
                            .foregroundStyle(PolarColors.ink)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                        if remindersActive && model.notifications.scheduledCount > 0 {
                            Circle()
                                .fill(accent)
                                .frame(width: 7, height: 7)
                                .offset(x: -9, y: 10)
                                .accessibilityHidden(true)
                        }
                    }
                }
                .accessibilityLabel(
                    remindersActive
                        ? PolarL10n.string(
                            "apple_library.calendarRemindersEnabledA11y",
                            defaultValue: "Episode reminders enabled, open notification settings"
                        )
                        : PolarL10n.string(
                            "apple_library.calendarRemindersA11y",
                            defaultValue: "Episode reminders and notification settings"
                        )
                )
            }
        }
        .onAppear {
            networkMonitor.start()
        }
        .onDisappear {
            networkMonitor.stop()
        }
        .onChange(of: mode) { _, next in
            if next == .upcoming {
                if isPhoneLandscape {
                    selectedDateKey = nil
                }
                lastAutoScrolledKey = nil
                upcomingScrollEpoch += 1
            }
        }
        .onChange(of: selectedDateKey) { _, next in
            if next == nil && mode == .upcoming {
                lastAutoScrolledKey = nil
                upcomingScrollEpoch += 1
            }
        }
        .onChange(of: profileLoadKey) { _, _ in
            upcomingEntries = []
            allEntries = []
            loadedUpcoming = false
            loadedAll = false
            loadError = nil
            hiddenByViewingLimitCount = 0
            lastAutoScrolledKey = nil
            upcomingScrollEpoch += 1
        }
        .task(id: "\(mode.rawValue)|\(isSplitLayout)|\(profileLoadKey)") {
            if isSplitLayout {
                await loadBothForSplit(force: false)
            } else {
                await loadForMode(mode, force: false)
            }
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
            .polarityPreferences(model.settings)
        }
    }

    // MARK: - Compact (iPhone) Layout

    private var compactBody: some View {
        VStack(spacing: 0) {
            modeBar

            Group {
                if isPhoneLandscape {
                    if loading && upcomingEntries.isEmpty && allEntries.isEmpty {
                        skeletonContent
                    } else if let loadError, upcomingEntries.isEmpty && allEntries.isEmpty {
                        errorStateView(loadError)
                    } else if trackedShowCount == 0 && upcomingEntries.isEmpty && allEntries.isEmpty {
                        emptyNoShowsView
                    } else {
                        compactLandscapeSplitBody
                    }
                } else if loading && activeEntries.isEmpty {
                    skeletonContent
                } else if let loadError, activeEntries.isEmpty {
                    errorStateView(loadError)
                } else if trackedShowCount == 0 && activeEntries.isEmpty {
                    emptyNoShowsView
                } else if mode == .upcoming {
                    upcomingContent
                } else {
                    monthContent
                }
            }
        }
    }

    private var compactLandscapeSplitBody: some View {
        GeometryReader { geo in
            let availableWidth = max(0, geo.size.width - gutter * 2 - PolarSpacing.md)
            let calendarWidth = min(320, max(270, availableWidth * 0.43))

            HStack(alignment: .top, spacing: PolarSpacing.md) {
                ScrollView(showsIndicators: false) {
                    VStack(alignment: .leading, spacing: PolarSpacing.xs) {
                        monthGridCard

                        if let selectedKey = selectedDateKey {
                            let formattedDate = formattedDateTitle(selectedKey)
                            PolarChip(selected: true) {
                                withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                    selectedDateKey = nil
                                }
                            } label: {
                                Text(formattedDate)
                                    .monospacedDigit()
                                Image(systemName: "xmark")
                                    .font(.polar(11, weight: .bold, relativeTo: .caption))
                            }
                            .accessibilityLabel(
                                PolarL10n.format(
                                    "apple_library.calendarClearDateA11y",
                                    defaultValue: "Clear selected date %1$@",
                                    formattedDate
                                )
                            )
                        }
                    }
                    .padding(.top, PolarSpacing.xxs)
                    .padding(.bottom, PolarSpacing.md)
                }
                .frame(width: calendarWidth)

                splitAgendaPane
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .padding(.horizontal, gutter)
        }
    }

    // MARK: - Regular (iPad) Adaptive Split Calendar + Agenda Layout

    private var regularSplitBody: some View {
        Group {
            if loading && upcomingEntries.isEmpty && allEntries.isEmpty {
                skeletonContent
            } else if let loadError, upcomingEntries.isEmpty && allEntries.isEmpty {
                errorStateView(loadError)
            } else if trackedShowCount == 0 && upcomingEntries.isEmpty && allEntries.isEmpty {
                emptyNoShowsView
            } else {
                HStack(alignment: .top, spacing: PolarSpacing.lg) {
                    ScrollView(showsIndicators: false) {
                        VStack(alignment: .leading, spacing: PolarSpacing.md) {
                            monthGridCard

                            HStack(spacing: 8) {
                                PolarChip(L10n.Anime.upcoming, selected: selectedDateKey == nil && mode == .upcoming) {
                                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                        selectedDateKey = nil
                                        mode = .upcoming
                                    }
                                }
                                PolarChip(
                                    PolarL10n.string("apple_library.calendarThisMonth", defaultValue: "This Month"),
                                    selected: selectedDateKey == nil && mode == .month
                                ) {
                                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                        selectedDateKey = nil
                                        mode = .month
                                    }
                                }
                            }
                            .sensoryFeedback(.selection, trigger: mode)

                            if let selectedKey = selectedDateKey {
                                let formattedDate = formattedDateTitle(selectedKey)
                                PolarChip(selected: true) {
                                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                        selectedDateKey = nil
                                    }
                                } label: {
                                    Text(formattedDate)
                                        .monospacedDigit()
                                    Image(systemName: "xmark")
                                        .font(.polar(11, weight: .bold, relativeTo: .caption))
                                }
                                .accessibilityLabel(
                                    PolarL10n.format(
                                        "apple_library.calendarClearDateA11y",
                                        defaultValue: "Clear selected date %1$@",
                                        formattedDate
                                    )
                                )
                            }

                            remindersStatusCard
                        }
                        .padding(.top, PolarSpacing.sm)
                        .padding(.bottom, PolarSpacing.xl)
                    }
                    .frame(width: 356)

                    splitAgendaPane
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .padding(.horizontal, gutter)
            }
        }
    }

    private var remindersStatusCard: some View {
        NavigationLink {
            NotificationsSettingsView(model: model)
        } label: {
            PolarNoticeCard(
                icon: remindersActive ? "bell.badge" : "bell",
                title: remindersActive
                    ? PolarL10n.string("apple_library.calendarRemindersOn", defaultValue: "Episode Reminders On")
                    : PolarL10n.string("apple_library.calendarReminders", defaultValue: "Episode Reminders"),
                message: remindersActive
                    ? PolarL10n.format(
                        "apple_library.calendarRemindersScheduled",
                        defaultValue: "%1$lld upcoming reminders scheduled.",
                        Int64(model.notifications.scheduledCount)
                    )
                    : PolarL10n.string(
                        "apple_library.calendarRemindersPrompt",
                        defaultValue: "Turn on notifications to get alerted when new episodes air."
                    ),
                trailing: {
                    Image(systemName: "chevron.forward")
                        .font(.polar(13, weight: .semibold, relativeTo: .caption))
                        .foregroundStyle(PolarColors.inkTertiary)
                        .padding(.top, 2)
                }
            )
        }
        .buttonStyle(PosterPressStyle())
        .accessibilityHint(
            PolarL10n.string("apple_library.calendarRemindersHint", defaultValue: "Opens notification reminder settings")
        )
    }

    @ViewBuilder
    private var splitAgendaPane: some View {
        if selectedDateKey != nil || mode == .month {
            let title = selectedDateKey.map { formattedDateTitle($0) }
                ?? Self.formatMonthYear(displayedMonth)
            let totalEpisodes = monthGroups.reduce(0) { $0 + $1.episodes.count }

            ScrollView {
                VStack(alignment: .leading, spacing: PolarSpacing.md) {
                    if networkMonitor.isOffline {
                        offlineCachedNotice
                    }

                    PolarSectionHeader(title, count: totalEpisodes) {
                        if selectedDateKey != nil {
                            Button(PolarL10n.string("apple_library.calendarWholeMonth", defaultValue: "Whole Month")) {
                                withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                    selectedDateKey = nil
                                }
                            }
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        }
                    }

                    if monthGroups.isEmpty {
                        monthEmptyBlock
                    } else {
                        LazyVStack(alignment: .leading, spacing: PolarSpacing.md) {
                            ForEach(monthGroups) { group in
                                daySectionView(group, horizontalPadding: 0)
                            }
                        }
                    }
                }
                .padding(.top, isPhoneLandscape ? PolarSpacing.xxs : PolarSpacing.sm)
                .padding(.bottom, PolarSpacing.xl)
            }
            .refreshable {
                await loadBothForSplit(force: true)
            }
        } else {
            upcomingAgendaScrollView(horizontalPadding: 0) {
                await loadBothForSplit(force: true)
            }
        }
    }

    // MARK: Mode Picker

    private var modeBar: some View {
        Picker(PolarL10n.string("apple_library.calendarViewPicker", defaultValue: "View"), selection: $mode) {
            ForEach(Mode.allCases) { m in
                Text(m.title).tag(m)
            }
        }
        .pickerStyle(.segmented)
        .controlSize(isPhoneLandscape ? .small : .regular)
        .padding(.horizontal, gutter)
        .padding(.vertical, isPhoneLandscape ? 4 : PolarSpacing.xs)
        .sensoryFeedback(.selection, trigger: mode)
    }

    // MARK: Upcoming Agenda Feed

    @ViewBuilder
    private var upcomingContent: some View {
        upcomingAgendaScrollView(horizontalPadding: gutter) {
            await loadForMode(.upcoming, force: true)
        }
    }

    @ViewBuilder
    private func upcomingAgendaScrollView(
        horizontalPadding: CGFloat,
        onRefresh: @escaping () async -> Void
    ) -> some View {
        if upcomingGroups.isEmpty {
            if hiddenByViewingLimitCount > 0 {
                viewingLimitEmptyView
            } else {
                PolarEmptyState(
                    icon: "calendar.badge.clock",
                    title: PolarL10n.string("apple_library.calendarEmptyTitle", defaultValue: "Nothing Scheduled Yet"),
                    message: PolarL10n.format(
                        "apple_library.calendarEmptyMessage",
                        defaultValue: "Nothing aired in the last week, and nothing's scheduled in the next 90 days for your %1$lld shows.",
                        Int64(trackedShowCount)
                    ),
                    actionTitle: isSplitLayout ? nil : PolarL10n.string("apple_library.calendarBrowseAllDates", defaultValue: "Browse All Dates"),
                    actionIcon: isSplitLayout ? nil : "calendar",
                    action: isSplitLayout ? nil : {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            mode = .month
                        }
                    }
                )
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        } else {
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: PolarSpacing.md) {
                        if networkMonitor.isOffline {
                            offlineCachedNotice
                                .padding(.horizontal, horizontalPadding)
                        }

                        if isSplitLayout {
                            PolarSectionHeader(
                                PolarL10n.string("apple_library.calendarUpcomingEpisodes", defaultValue: "Upcoming Episodes"),
                                count: upcomingEntries.count
                            ) {
                                if let targetId = todayGroupId {
                                    todayJumpButton(targetId: targetId, proxy: proxy)
                                }
                            }
                            .padding(.horizontal, horizontalPadding)
                        } else {
                            HStack(spacing: PolarSpacing.xs) {
                                Text(
                                    PolarL10n.string(
                                        "apple_library.calendarSubtitle",
                                        defaultValue: "New episodes of the shows in My List and the ones you watch."
                                    )
                                )
                                .polarText(.caption)
                                .foregroundStyle(PolarColors.inkSecondary)
                                Spacer()
                                if let targetId = todayGroupId {
                                    todayJumpButton(targetId: targetId, proxy: proxy)
                                }
                            }
                            .padding(.horizontal, horizontalPadding)
                            .padding(.top, PolarSpacing.xxs)
                        }

                        if hiddenByViewingLimitCount > 0 {
                            PolarNoticeCard(
                                icon: "lock.shield",
                                message: PolarL10n.format(
                                    "apple_library.calendarViewingLimitPartial",
                                    defaultValue: "%1$@. Some series from this account are hidden.",
                                    ViewingLimit.notice
                                )
                            )
                            .padding(.horizontal, horizontalPadding)
                        }

                        ForEach(Array(upcomingGroups.enumerated()), id: \.element.id) { index, group in
                            VStack(alignment: .leading, spacing: PolarSpacing.xs) {
                                if index == firstUpcomingIndex && index > 0 && group.dayOffset > 0 {
                                    HStack(spacing: 8) {
                                        Rectangle()
                                            .fill(PolarColors.hairlineStrong)
                                            .frame(height: 1)
                                        Text(PolarL10n.string("apple_library.calendarComingUp", defaultValue: "Coming Up"))
                                            .polarText(.micro)
                                            .foregroundStyle(PolarColors.inkSecondary)
                                        Rectangle()
                                            .fill(PolarColors.hairlineStrong)
                                            .frame(height: 1)
                                    }
                                    .padding(.horizontal, horizontalPadding)
                                    .padding(.vertical, 4)
                                }

                                daySectionView(group, horizontalPadding: horizontalPadding)
                            }
                            .id(group.id)
                        }
                    }
                    .padding(.top, isRegular ? PolarSpacing.sm : (isPhoneLandscape ? PolarSpacing.xxs : 0))
                    .padding(.bottom, PolarSpacing.xl)
                }
                .refreshable {
                    await onRefresh()
                }
                .task(id: "\(upcomingScrollEpoch)|\(loadedUpcoming)|\(todayGroupId ?? "")|\(upcomingGroups.count)") {
                    guard loadedUpcoming,
                          let target = todayGroupId,
                          let targetIdx = upcomingGroups.firstIndex(where: { $0.id == target }),
                          targetIdx > 0 else { return }
                    let scrollKey = "\(upcomingScrollEpoch)|\(target)"
                    guard lastAutoScrolledKey != scrollKey else { return }
                    lastAutoScrolledKey = scrollKey
                    try? await Task.sleep(for: .milliseconds(35))
                    guard !Task.isCancelled else { return }
                    proxy.scrollTo(target, anchor: .top)
                }
            }
        }
    }

    private func todayJumpButton(targetId: String, proxy: ScrollViewProxy) -> some View {
        Button(PolarL10n.string("apple_library.today", defaultValue: "Today")) {
            PolarHaptics.selection()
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

    // MARK: Interactive Month Calendar

    private var monthContent: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: PolarSpacing.md) {
                if networkMonitor.isOffline {
                    offlineCachedNotice
                        .padding(.horizontal, gutter)
                }

                monthGridCard
                    .padding(.horizontal, gutter)
                    .padding(.top, PolarSpacing.xxs)

                if let selectedKey = selectedDateKey {
                    HStack {
                        Text(formattedDateTitle(selectedKey))
                            .polarText(.headline)
                            .monospacedDigit()
                            .foregroundStyle(PolarColors.ink)
                        Spacer()
                        Button(PolarL10n.string("apple_library.calendarShowWholeMonth", defaultValue: "Show Whole Month")) {
                            withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                selectedDateKey = nil
                            }
                        }
                        .font(.polar(.caption, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .padding(.horizontal, gutter)
                }

                if monthGroups.isEmpty {
                    monthEmptyBlock
                        .padding(.horizontal, gutter)
                } else {
                    LazyVStack(alignment: .leading, spacing: PolarSpacing.md) {
                        ForEach(monthGroups) { group in
                            daySectionView(group, horizontalPadding: gutter)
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

    private var monthEmptyBlock: some View {
        VStack(spacing: 8) {
            Image(systemName: "calendar")
                .font(.polar(26, weight: .regular, relativeTo: .title2))
                .foregroundStyle(PolarColors.inkTertiary)
                .accessibilityHidden(true)
            Text(
                hiddenByViewingLimitCount > 0 && allEntries.isEmpty
                    ? ViewingLimit.notice
                    : selectedDateKey != nil
                        ? PolarL10n.string("apple_library.calendarNoEpisodesOnDate", defaultValue: "No episodes air on this date.")
                        : PolarL10n.format(
                            "apple_library.calendarNoEpisodesInMonth",
                            defaultValue: "No episodes scheduled in %1$@.",
                            Self.formatMonthYear(displayedMonth)
                        )
            )
            .polarText(.body)
            .foregroundStyle(PolarColors.inkSecondary)
            .multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 36)
    }

    private var monthGridCard: some View {
        let cal = Self.localizedGregorianCalendar
        let days = cal.monthGridDates(for: displayedMonth)
        let symbols = cal.orderedVeryShortWeekdaySymbols
        let navButtonSize: CGFloat = isPhoneLandscape ? 36 : 44
        let dayCircleSize: CGFloat = isPhoneLandscape ? 28 : 34
        let dayCellMinHeight: CGFloat = isPhoneLandscape ? 36 : 44
        let dotSize: CGFloat = isPhoneLandscape ? 4 : 5

        return VStack(spacing: isPhoneLandscape ? 8 : 12) {
            HStack {
                Button {
                    PolarHaptics.selection()
                    shiftMonth(by: -1)
                } label: {
                    Image(systemName: "chevron.backward")
                        .font(.polar(.subheadline, weight: .bold))
                        .foregroundStyle(PolarColors.ink)
                        .frame(width: navButtonSize, height: navButtonSize)
                        .background(PolarColors.surfaceElevated, in: Circle())
                        .contentShape(Circle())
                }
                .buttonStyle(PolarPressStyle())
                .accessibilityLabel(PolarL10n.string("apple_library.calendarPreviousMonth", defaultValue: "Previous month"))

                Spacer()

                Text(Self.formatMonthYear(displayedMonth))
                    .polarText(.headline)
                    .monospacedDigit()
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                    .minimumScaleFactor(0.85)

                Spacer()

                Button {
                    PolarHaptics.selection()
                    shiftMonth(by: 1)
                } label: {
                    Image(systemName: "chevron.forward")
                        .font(.polar(.subheadline, weight: .bold))
                        .foregroundStyle(PolarColors.ink)
                        .frame(width: navButtonSize, height: navButtonSize)
                        .background(PolarColors.surfaceElevated, in: Circle())
                        .contentShape(Circle())
                }
                .buttonStyle(PolarPressStyle())
                .accessibilityLabel(PolarL10n.string("apple_library.calendarNextMonth", defaultValue: "Next month"))
            }

            LazyVGrid(
                columns: Array(repeating: GridItem(.flexible(), spacing: isPhoneLandscape ? 2 : 4), count: 7),
                spacing: isPhoneLandscape ? 2 : 6
            ) {
                ForEach(Array(symbols.enumerated()), id: \.offset) { _, sym in
                    Text(sym)
                        .polarText(.micro)
                        .foregroundStyle(PolarColors.inkTertiary)
                        .frame(maxWidth: .infinity)
                }

                ForEach(days, id: \.self) { date in
                    let key = Self.isoDateFormatter.string(from: date)
                    let inMonth = cal.isDate(date, equalTo: displayedMonth, toGranularity: .month)
                    let isToday = key == todayKey
                    let isSelected = key == selectedDateKey
                    let epCount = entriesByDateKey[key]?.count ?? 0
                    let dateTitle = formattedDateTitle(key)

                    Button {
                        PolarHaptics.selection()
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            let nextKey = (selectedDateKey == key) ? nil : key
                            selectedDateKey = nextKey
                            if isPhoneLandscape && nextKey != nil {
                                mode = .month
                            }
                        }
                    } label: {
                        VStack(spacing: isPhoneLandscape ? 2 : 3) {
                            Text(PolarL10n.shared.formatNumber(cal.component(.day, from: date)))
                                .font(.polar(isPhoneLandscape ? 13 : 15, weight: (isToday || isSelected) ? .bold : .medium, relativeTo: .subheadline).monospacedDigit())
                                .foregroundStyle(
                                    isSelected ? PolarColors.pillInk
                                        : isToday ? PolarColors.ink
                                        : inMonth ? PolarColors.ink : PolarColors.inkTertiary.opacity(0.45)
                                )
                                .frame(width: dayCircleSize, height: dayCircleSize)
                                .background {
                                    if isSelected {
                                        Circle().fill(PolarColors.pillLight)
                                    } else if isToday {
                                        Circle().strokeBorder(PolarColors.ink.opacity(0.60), lineWidth: 1.5)
                                    }
                                }

                            Circle()
                                .fill(epCount > 0 ? (isSelected ? accent : PolarColors.ink.opacity(0.72)) : Color.clear)
                                .frame(width: dotSize, height: dotSize)
                        }
                        .frame(maxWidth: .infinity, minHeight: dayCellMinHeight)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(
                        epCount > 0
                            ? PolarL10n.format(
                                "apple_library.calendarDayWithEpisodesA11y",
                                defaultValue: "%1$@, %2$lld episodes",
                                dateTitle,
                                Int64(epCount)
                            )
                            : dateTitle
                    )
                    .accessibilityAddTraits(isSelected ? .isSelected : [])
                }
            }
        }
        .padding(isPhoneLandscape ? 10 : 14)
        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.notice, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.notice, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
        .simultaneousGesture(
            DragGesture(minimumDistance: 28, coordinateSpace: .local)
                .onEnded { value in
                    let dx = value.translation.width
                    let dy = value.translation.height
                    guard abs(dx) > 48, abs(dx) > abs(dy) * 1.35 else { return }
                    PolarHaptics.selection()
                    let isRTL = layoutDirection == .rightToLeft
                    shiftMonth(by: (dx < 0) != isRTL ? 1 : -1)
                }
        )
        .accessibilityHint(PolarL10n.string("apple_library.calendarSwipeMonthsHint", defaultValue: "Swipe left or right to switch months"))
    }

    // MARK: Day Section & Episode Row

    private func daySectionView(_ group: DayGroup, horizontalPadding: CGFloat) -> some View {
        let isToday = group.dayOffset == 0
        let isPast = group.dayOffset < 0
        let watched = watchedVideoIDs
        let inProgress = inProgressByVideoID

        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                HStack(spacing: 6) {
                    if isToday {
                        Circle()
                            .fill(accent)
                            .frame(width: 7, height: 7)
                            .accessibilityHidden(true)
                    }
                    Text(dayHeaderTitle(group))
                        .polarText(.headline)
                        .monospacedDigit()
                        .foregroundStyle(isPast ? PolarColors.inkSecondary : PolarColors.ink)
                }
                Spacer()
                Text(shortFormattedDate(group.airDate))
                    .polarText(.caption)
                    .monospacedDigit()
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            .padding(.horizontal, horizontalPadding)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)

            VStack(spacing: 8) {
                ForEach(group.episodes, id: \.videoId) { entry in
                    let isWatched = watched.contains(entry.videoId)
                    let progressFraction = inProgress[entry.videoId]?.progressFraction
                    CalendarEpisodeRow(
                        entry: entry,
                        model: model,
                        isWatched: isWatched,
                        progressFraction: progressFraction,
                        blurThumbnail: spoilers.blurStills && !isWatched && entry.dayOffset <= 0,
                        hideEpisodeTitle: spoilers.hideOverviews && !isWatched,
                        isLaunching: quickPlayingVideoId == entry.videoId,
                        onPlay: {
                            Task { await quickPlayEpisode(entry) }
                        },
                        onToggleWatched: {
                            toggleWatched(entry, currentlyWatched: isWatched)
                        }
                    )
                }
            }
            .padding(.horizontal, horizontalPadding)
        }
        .opacity(isPast ? 0.84 : 1.0)
    }

    // MARK: Skeleton, Offline, Error & Empty States

    private var offlineCachedNotice: some View {
        PolarNoticeCard(
            icon: "wifi.slash",
            title: PolarL10n.string("apple_library.offlineTitle", defaultValue: "Offline"),
            message: PolarL10n.string(
                "apple_library.calendarOfflineMessage",
                defaultValue: "Showing cached episode air dates. Pull to refresh once you're back online."
            )
        )
    }

    private func errorStateView(_ message: String) -> some View {
        PolarErrorState(
            title: networkMonitor.isOffline
                ? PolarL10n.string("apple_library.youreOffline", defaultValue: "You're Offline")
                : PolarL10n.string("apple_library.calendarLoadErrorTitle", defaultValue: "Couldn't Load Calendar"),
            message: message,
            icon: networkMonitor.isOffline ? "wifi.slash" : "wifi.exclamationmark",
            isRetrying: loading,
            onRetry: {
                Task {
                    if isSplitLayout {
                        await loadBothForSplit(force: true)
                    } else {
                        await loadForMode(mode, force: true)
                    }
                }
            }
        )
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var viewingLimitEmptyView: some View {
        PolarEmptyState(
            icon: "lock.shield",
            title: PolarL10n.string("apple_library.calendarViewingLimitTitle", defaultValue: "Hidden by Viewing Limit"),
            message: PolarL10n.format(
                "apple_library.calendarViewingLimitEmptyMessage",
                defaultValue: "%1$@. Switch profiles or adjust parental limits to view episodes for restricted shows.",
                ViewingLimit.notice
            )
        )
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var skeletonContent: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: PolarSpacing.lg) {
                ForEach(0..<3, id: \.self) { _ in
                    VStack(alignment: .leading, spacing: 10) {
                        PolarSkeleton(cornerRadius: 6)
                            .frame(width: 130, height: 18)
                        ForEach(0..<2, id: \.self) { _ in
                            PolarSkeleton(cornerRadius: PolarRadii.card)
                                .frame(height: 82)
                        }
                    }
                }
            }
            .padding(gutter)
        }
    }

    private var emptyNoShowsView: some View {
        PolarEmptyState(
            icon: "calendar",
            title: PolarL10n.string("apple_library.calendarNoShowsTitle", defaultValue: "No Shows to Follow Yet"),
            message: PolarL10n.string(
                "apple_library.calendarNoShowsMessage",
                defaultValue: "Add series to My List or start watching a show to see their upcoming and recently aired episodes here."
            ),
            actionTitle: PolarL10n.string("apple_library.calendarDiscoverShows", defaultValue: "Discover Shows"),
            actionIcon: "square.grid.2x2.fill",
            action: {
                model.selectedTab = .discover
            }
        )
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: Actions & Formatting Helpers

    private func jumpToToday() {
        PolarHaptics.selection()
        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
            displayedMonth = Self.gregorianCalendar.startOfMonth(for: Date())
            selectedDateKey = nil
        }
    }

    private func shiftMonth(by delta: Int) {
        let cal = Self.gregorianCalendar
        if let next = cal.date(byAdding: .month, value: delta, to: displayedMonth) {
            withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                displayedMonth = cal.startOfMonth(for: next)
                selectedDateKey = nil
            }
        }
    }

    private func toggleWatched(_ entry: CalendarEntryInfo, currentlyWatched: Bool) {
        let code = PolarL10n.format(
            "apple_library.seasonEpisodeCompact",
            defaultValue: "S%1$lld E%2$lld",
            Int64(entry.season),
            Int64(entry.episode)
        )
        if currentlyWatched {
            let prior = model.markEpisodesUnwatched([entry.videoId])
            polarToast?.showUndo(
                PolarL10n.format(
                    "apple_library.calendarMarkedEpisodeUnwatched",
                    defaultValue: "Marked %1$@ unwatched",
                    code
                )
            ) {
                model.restoreResumes(prior)
            }
        } else {
            let prior = model.continueWatching.filter { $0.videoId == entry.videoId }
                + model.watchHistory.filter { $0.videoId == entry.videoId }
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
            polarToast?.showUndo(
                PolarL10n.format(
                    "apple_library.calendarMarkedEpisodeWatched",
                    defaultValue: "Marked %1$@ watched",
                    code
                )
            ) {
                if prior.isEmpty {
                    model.markUnwatched(videoId: entry.videoId)
                } else {
                    model.restoreResumes(prior)
                }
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
        let resumeAt = (existingResume?.progressFraction ?? 0) < PolarWatched.threshold
            ? (existingResume?.position ?? 0)
            : 0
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
        case 0: return PolarL10n.string("apple_library.today", defaultValue: "Today")
        case 1: return PolarL10n.string("apple_library.tomorrow", defaultValue: "Tomorrow")
        case -1: return PolarL10n.string("apple_library.yesterday", defaultValue: "Yesterday")
        default:
            if let d = Self.isoDateFormatter.date(from: group.airDate) {
                return Self.formatWeekdayMonthDay(d)
            }
            return group.airDate
        }
    }

    private func shortFormattedDate(_ airDate: String) -> String {
        if let d = Self.isoDateFormatter.date(from: airDate) {
            return Self.formatShortMonthDay(d)
        }
        return airDate
    }

    private func formattedDateTitle(_ airDate: String) -> String {
        if airDate == todayKey { return PolarL10n.string("apple_library.today", defaultValue: "Today") }
        if let d = Self.isoDateFormatter.date(from: airDate) {
            return Self.formatWeekdayMonthDay(d)
        }
        return airDate
    }

    private func filterByViewingLimit(
        _ entries: [CalendarEntryInfo],
        client: PolarClient
    ) async -> (allowed: [CalendarEntryInfo], hiddenCount: Int) {
        let viewing = ViewingLimit.active(for: model)
        guard viewing.isRestricted, !entries.isEmpty else {
            return (entries, 0)
        }
        var seenShows = Set<String>()
        var showCards: [Card] = []
        for entry in entries where seenShows.insert(entry.showId).inserted {
            showCards.append(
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
            )
        }
        let allowedShows = await ViewingLimitCertificationResolver.shared.filterCards(
            showCards,
            limit: viewing,
            client: client
        )
        let allowedIDs = Set(allowedShows.map(\.id))
        let filtered = entries.filter { allowedIDs.contains($0.showId) }
        return (filtered, max(0, entries.count - filtered.count))
    }

    private func verifyConnectivityIfEmpty(
        rawCount: Int,
        client: PolarClient
    ) async -> String? {
        guard rawCount == 0, let sampleSeriesID = trackedSeriesIDs.first else {
            return nil
        }
        if networkMonitor.isOffline {
            return PolarL10n.string(
                "apple_library.calendarOfflineError",
                defaultValue: "You're offline. Reconnect to check upcoming episode air dates."
            )
        }
        do {
            _ = try await client.meta(kind: "series", id: sampleSeriesID)
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    private func loadBothForSplit(force: Bool) async {
        guard let client = model.client else {
            loadError = PolarL10n.string("apple_library.coreUnavailable", defaultValue: "Polarity core is unavailable.")
            loading = false
            return
        }
        if loadedUpcoming && loadedAll && !force { return }
        loading = true
        loadError = nil
        async let rawUpcomingTask = client.calendarEpisodes(includeAll: false)
        async let rawAllTask = client.calendarEpisodes(includeAll: true)
        let (rawUpcoming, rawAll) = await (rawUpcomingTask, rawAllTask)
        guard !Task.isCancelled else { return }

        let (filteredUpcoming, hiddenUpcoming) = await filterByViewingLimit(rawUpcoming, client: client)
        let (filteredAll, hiddenAll) = await filterByViewingLimit(rawAll, client: client)
        guard !Task.isCancelled else { return }

        if let error = await verifyConnectivityIfEmpty(rawCount: rawUpcoming.count + rawAll.count, client: client) {
            guard !Task.isCancelled else { return }
            loadError = error
            loading = false
            return
        }

        upcomingEntries = filteredUpcoming
        allEntries = filteredAll
        hiddenByViewingLimitCount = max(hiddenUpcoming, hiddenAll)
        loadedUpcoming = true
        loadedAll = true
        loading = false
        if force {
            lastAutoScrolledKey = nil
            upcomingScrollEpoch += 1
        }
    }

    private func loadForMode(_ target: Mode, force: Bool) async {
        guard let client = model.client else {
            loadError = PolarL10n.string("apple_library.coreUnavailable", defaultValue: "Polarity core is unavailable.")
            loading = false
            return
        }
        switch target {
        case .upcoming:
            if loadedUpcoming && !force { return }
            loading = true
            loadError = nil
            let raw = await client.calendarEpisodes(includeAll: false)
            guard !Task.isCancelled else { return }
            let (filtered, hidden) = await filterByViewingLimit(raw, client: client)
            guard !Task.isCancelled else { return }
            if let error = await verifyConnectivityIfEmpty(rawCount: raw.count, client: client) {
                guard !Task.isCancelled else { return }
                loadError = error
                loading = false
                return
            }
            upcomingEntries = filtered
            hiddenByViewingLimitCount = hidden
            loadedUpcoming = true
            loading = false
            if force {
                lastAutoScrolledKey = nil
                upcomingScrollEpoch += 1
            }
        case .month:
            if loadedAll && !force { return }
            loading = true
            loadError = nil
            let raw = await client.calendarEpisodes(includeAll: true)
            guard !Task.isCancelled else { return }
            let (filtered, hidden) = await filterByViewingLimit(raw, client: client)
            guard !Task.isCancelled else { return }
            if let error = await verifyConnectivityIfEmpty(rawCount: raw.count, client: client) {
                guard !Task.isCancelled else { return }
                loadError = error
                loading = false
                return
            }
            allEntries = filtered
            hiddenByViewingLimitCount = hidden
            loadedAll = true
            loading = false
        }
    }
}

// MARK: - Network Reachability Monitor

@MainActor
@Observable
private final class CalendarNetworkMonitor {
    private final class TeardownBox: @unchecked Sendable {
        var monitor: NWPathMonitor?

        func cancel() {
            monitor?.cancel()
            monitor = nil
        }

        deinit {
            monitor?.cancel()
        }
    }

    private(set) var isOffline = false

    @ObservationIgnored private let teardown = TeardownBox()
    @ObservationIgnored private let queue = DispatchQueue(label: "polarity.calendar.network")

    func start() {
        guard teardown.monitor == nil else { return }
        let monitor = NWPathMonitor()
        teardown.monitor = monitor
        monitor.pathUpdateHandler = { [weak self] path in
            let offline = path.status != .satisfied
            Task { @MainActor [weak self] in
                guard let self, self.isOffline != offline else { return }
                self.isOffline = offline
            }
        }
        monitor.start(queue: queue)
    }

    func stop() {
        teardown.cancel()
    }
}

// MARK: - Calendar Episode Row

private struct CalendarEpisodeRow: View {
    let entry: CalendarEntryInfo
    @Bindable var model: AppModel
    let isWatched: Bool
    let progressFraction: Double?
    let blurThumbnail: Bool
    let hideEpisodeTitle: Bool
    let isLaunching: Bool
    let onPlay: () -> Void
    let onToggleWatched: () -> Void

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
        PolarL10n.format(
            "apple_library.seasonEpisodeCompact",
            defaultValue: "S%1$lld E%2$lld",
            Int64(entry.season),
            Int64(entry.episode)
        )
    }

    private var episodeSubtitle: String {
        let fallback = PolarL10n.format(
            "apple_library.seasonAndEpisodeFull",
            defaultValue: "Season %1$lld, Episode %2$lld",
            Int64(entry.season),
            Int64(entry.episode)
        )
        if hideEpisodeTitle {
            return fallback
        }
        if let title = entry.episodeTitle, !title.isEmpty,
           title.caseInsensitiveCompare("Episode \(entry.episode)") != .orderedSame,
           title.caseInsensitiveCompare(L10n.Media.episodeNumber(episode: Int(entry.episode))) != .orderedSame {
            return title
        }
        return fallback
    }

    private var statusBadge: String {
        if isWatched { return PolarL10n.string("apple_library.watched", defaultValue: "Watched") }
        switch entry.dayOffset {
        case ..<0: return PolarL10n.string("apple_library.aired", defaultValue: "Aired")
        case 0: return PolarL10n.string("apple_library.today", defaultValue: "Today")
        case 1: return PolarL10n.string("apple_library.tomorrow", defaultValue: "Tomorrow")
        default:
            return PolarL10n.format(
                "apple_library.inDaysShort",
                defaultValue: "In %1$lldd",
                Int64(entry.dayOffset)
            )
        }
    }

    private var artURL: String? {
        (isAired ? entry.thumbnail : nil) ?? entry.showBackground ?? entry.showPoster
    }

    private var rowAccessibilityLabel: String {
        var parts = [entry.showName, episodeCodeText, episodeSubtitle, statusBadge]
        if let progressFraction, !isWatched {
            parts.append(
                PolarL10n.format(
                    "apple_library.percentWatchedA11y",
                    defaultValue: "%1$lld percent watched",
                    Int64((progressFraction * 100).rounded())
                )
            )
        }
        return parts.joined(separator: ", ")
    }

    var body: some View {
        HStack(spacing: 12) {
            rowTrigger {
                HStack(spacing: 12) {
                    thumbnailView

                    VStack(alignment: .leading, spacing: 3) {
                        HStack(spacing: 6) {
                            Text(entry.showName)
                                .polarText(.headline)
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                            Spacer(minLength: 4)
                            statusPill
                        }

                        Text(episodeSubtitle)
                            .polarText(.caption)
                            .monospacedDigit()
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
                                .tint(PolarColors.ink)
                        } else {
                            Image(systemName: "play.fill")
                                .font(.polar(13, weight: .bold, relativeTo: .caption))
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
                .accessibilityLabel(
                    PolarL10n.format(
                        "apple_library.calendarPlayEpisodeA11y",
                        defaultValue: "Play %1$@ %2$@",
                        entry.showName,
                        episodeCodeText
                    )
                )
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
        #if os(iOS)
        .hoverEffect(.highlight)
        #endif
        .contextMenu {
            if isAired {
                Button(action: onPlay) {
                    Label(
                        progressFraction != nil
                            ? PolarL10n.format("apple_library.resumeTarget", defaultValue: "Resume %1$@", episodeCodeText)
                            : PolarL10n.format("apple_library.playTarget", defaultValue: "Play %1$@", episodeCodeText),
                        systemImage: "play.fill"
                    )
                }
                Button(action: onToggleWatched) {
                    Label(
                        isWatched
                            ? PolarL10n.format("apple_library.calendarMarkEpisodeUnwatched", defaultValue: "Mark %1$@ as Unwatched", episodeCodeText)
                            : PolarL10n.format("apple_library.calendarMarkEpisodeWatched", defaultValue: "Mark %1$@ as Watched", episodeCodeText),
                        systemImage: isWatched ? "arrow.uturn.backward.circle" : "checkmark.circle"
                    )
                }
                Divider()
            }
            CardContextMenu(card: showCard, model: model)
        }
    }

    private var thumbnailView: some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
        return ZStack {
            PolarImage(url: artURL, maxPixelSize: 320)
                .frame(width: 112, height: 64)
                .blur(radius: blurThumbnail ? 14 : 0)
                .clipped()

            VStack {
                HStack {
                    Spacer(minLength: 0)
                    if isWatched {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.polar(15, weight: .bold, relativeTo: .caption))
                            .foregroundStyle(PolarColors.good)
                            .frame(width: 22, height: 22)
                            .background(PolarColors.onArtworkScrim, in: Circle())
                            .padding(5)
                            .accessibilityHidden(true)
                    }
                }

                Spacer(minLength: 0)

                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text(episodeCodeText)
                            .font(.polar(10, weight: .bold, relativeTo: .caption2).monospacedDigit())
                            .foregroundStyle(PolarColors.onArtworkInk)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(PolarColors.onArtworkScrim, in: RoundedRectangle(cornerRadius: PolarRadii.ageChip, style: .continuous))
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 5)
                    .padding(.bottom, (progressFraction != nil && !isWatched) ? 0 : 5)

                    if let progressFraction, !isWatched {
                        GeometryReader { geo in
                            ZStack(alignment: .leading) {
                                Capsule()
                                    .fill(PolarColors.onArtworkInk.opacity(0.28))
                                Capsule()
                                    .fill(PolarColors.progress)
                                    .frame(width: max(4, geo.size.width * progressFraction))
                            }
                        }
                        .frame(height: 3.5)
                        .padding(.horizontal, 8)
                        .padding(.bottom, 5)
                    }
                }
            }
        }
        .frame(width: 112, height: 64)
        .clipShape(shape)
        .overlay(shape.strokeBorder(PolarColors.hairline, lineWidth: 0.5))
    }

    @ViewBuilder
    private var statusPill: some View {
        if isWatched {
            HStack(spacing: 3) {
                Image(systemName: "checkmark")
                    .font(.polar(9, weight: .bold, relativeTo: .caption2))
                Text(statusBadge)
            }
            .font(.polar(11, weight: .semibold, relativeTo: .caption2))
            .foregroundStyle(PolarColors.good)
            .padding(.horizontal, 7)
            .padding(.vertical, 2.5)
            .background(PolarColors.good.opacity(0.14), in: Capsule())
        } else {
            Text(statusBadge)
                .font(.polar(11, weight: .semibold, relativeTo: .caption2).monospacedDigit())
                .foregroundStyle(entry.dayOffset == 0 ? PolarColors.pillInk : PolarColors.inkSecondary)
                .padding(.horizontal, 7)
                .padding(.vertical, 2.5)
                .background(
                    (entry.dayOffset == 0 ? PolarColors.pillLight : PolarColors.surfaceElevated),
                    in: Capsule()
                )
        }
    }

    @ViewBuilder
    private func rowTrigger<Label: View>(@ViewBuilder content: @escaping () -> Label) -> some View {
        if drawer != nil {
            TitleDrawerButton(
                card: showCard,
                imageURL: artURL,
                cornerRadius: PolarRadii.episodeStill,
                initialSeason: Int(entry.season),
                initialEpisode: Int(entry.episode),
                initialVideoId: entry.videoId,
                accessibilityLabel: rowAccessibilityLabel,
                label: content
            )
        } else {
            NavigationLink(value: showCard) {
                content()
            }
            .buttonStyle(.plain)
            .accessibilityLabel(rowAccessibilityLabel)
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
        let syms = veryShortStandaloneWeekdaySymbols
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
