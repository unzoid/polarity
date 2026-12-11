import PolarKit
import SwiftUI

/// The bell (`src/phone/NotificationsSheet.tsx`): grouped notifications for newly aired episodes
/// of followed shows and completed/failed offline downloads, enforcing profile viewing limits,
/// user notification preferences, episode deep-linking, read/unread swipe actions, and error states.
struct NotificationsSheetView: View {
    @Bindable var model: AppModel
    @Environment(\.polarL10n) private var polarL10n
    var onOpenSettings: (() -> Void)? = nil
    @Environment(\.dismiss) private var dismiss
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.polarAccent) private var accent
    @Environment(\.motionReduced) private var reduceMotion

    @State private var rawEntries: [CalendarEntryInfo] = []
    @State private var resolvedCertifications: [String: CertResolution] = [:]
    @State private var loading = true
    @State private var loadError: String?
    @State private var filterUnreadOnly = false
    @State private var showingNotificationSettings = false
    @State private var pendingRouteToNotificationSettings = false
    @State private var feedbackCount = 0
    @State private var referenceDate = Date()

    private enum CertResolution: Equatable {
        case known(String)
        case unrated

        var certification: String? {
            switch self {
            case let .known(value): value
            case .unrated: nil
            }
        }
    }

    private struct NotificationItem: Identifiable {
        enum Kind {
            case episode(CalendarEntryInfo)
            case download(OfflineDownload)
        }

        let id: String
        let kind: Kind

        @MainActor
        static func episode(_ entry: CalendarEntryInfo) -> Self {
            Self(id: NotificationsManager.episodeNotificationID(videoId: entry.videoId), kind: .episode(entry))
        }

        @MainActor
        static func download(_ download: OfflineDownload) -> Self {
            Self(id: NotificationsManager.downloadNotificationID(id: download.id, state: download.state), kind: .download(download))
        }
    }

    private struct NotificationGroup: Identifiable {
        let id: String
        let title: String
        let items: [NotificationItem]
    }

    private var activeLimit: ViewingLimit {
        ViewingLimit.active(for: model)
    }

    private var allCategoriesDisabled: Bool {
        !model.notifications.episodesEnabled
            && !model.notifications.seasonsEnabled
            && !model.notifications.downloadsEnabled
    }

    private var preferenceFilteredEpisodes: [CalendarEntryInfo] {
        model.notifications.filterRecentEpisodes(
            rawEntries,
            startedShowIDs: model.startedShowIDs
        )
    }

    private var displayedEpisodes: [CalendarEntryInfo] {
        let limit = activeLimit
        guard limit.isRestricted else { return preferenceFilteredEpisodes }
        return preferenceFilteredEpisodes.filter { entry in
            guard let resolved = resolvedCertifications[entry.showId] else { return false }
            return limit.isAllowed(certification: resolved.certification)
        }
    }

    private var preferenceFilteredDownloads: [OfflineDownload] {
        model.notifications.filteredDownloadAlerts(from: model.downloads, limit: 5)
    }

    private var displayedDownloads: [OfflineDownload] {
        let limit = activeLimit
        guard limit.isRestricted else { return preferenceFilteredDownloads }
        return preferenceFilteredDownloads.filter { dl in
            if dl.metaId.hasPrefix("local:") { return true }
            guard let resolved = resolvedCertifications[dl.metaId] else { return false }
            return limit.isAllowed(certification: resolved.certification)
        }
    }

    private var hiddenByLimitCount: Int {
        guard activeLimit.isRestricted else { return 0 }
        let epHidden = max(0, preferenceFilteredEpisodes.count - displayedEpisodes.count)
        let dlHidden = max(0, preferenceFilteredDownloads.count - displayedDownloads.count)
        return epHidden + dlHidden
    }

    private var downloadAlertItems: [NotificationItem] {
        displayedDownloads.map { .download($0) }
    }

    private var allItems: [NotificationItem] {
        displayedEpisodes.map { .episode($0) } + downloadAlertItems
    }

    private var unreadCount: Int {
        allItems.filter { !model.notifications.isRead($0.id) }.count
    }

    private var groupedSections: [NotificationGroup] {
        func keep(_ item: NotificationItem) -> Bool {
            !filterUnreadOnly || !model.notifications.isRead(item.id)
        }

        let today = displayedEpisodes.filter { $0.dayOffset == 0 }.map { NotificationItem.episode($0) }.filter(keep)
        let yesterday = displayedEpisodes.filter { $0.dayOffset == -1 }.map { NotificationItem.episode($0) }.filter(keep)
        let earlier = displayedEpisodes.filter { $0.dayOffset <= -2 }.map { NotificationItem.episode($0) }.filter(keep)
        let downloads = downloadAlertItems.filter(keep)

        var groups: [NotificationGroup] = []
        if !today.isEmpty {
            groups.append(NotificationGroup(id: "today", title: PolarL10n.string("apple_settings.todayLabel", defaultValue: "Today"), items: today))
        }
        if !yesterday.isEmpty {
            groups.append(NotificationGroup(id: "yesterday", title: PolarL10n.string("apple_settings.yesterdayLabel", defaultValue: "Yesterday"), items: yesterday))
        }
        if !earlier.isEmpty {
            groups.append(NotificationGroup(id: "earlier", title: PolarL10n.string("apple_settings.earlierThisWeekLabel", defaultValue: "Earlier This Week"), items: earlier))
        }
        if !downloads.isEmpty {
            groups.append(NotificationGroup(id: "downloads", title: PolarL10n.string("apple_settings.offlineDownloadsLabel", defaultValue: "Offline Downloads"), items: downloads))
        }
        return groups
    }

    private var reloadKey: String {
        let profileKey = model.accountStatus.activeProfileId ?? "local"
        let wantsShows = model.notifications.episodesEnabled || model.notifications.seasonsEnabled
        return "\(profileKey)|\(activeLimit.cacheKey)|\(wantsShows ? 1 : 0)"
    }

    private var pendingCertKey: String {
        guard activeLimit.isRestricted else { return "unrestricted" }
        let showIDs = Set(preferenceFilteredEpisodes.map(\.showId)).sorted().joined(separator: ",")
        let dlIDs = Set(preferenceFilteredDownloads.map(\.metaId)).sorted().joined(separator: ",")
        return "\(activeLimit.cacheKey)|\(showIDs)|\(dlIDs)"
    }

    var body: some View {
        NavigationStack {
            let isInitialLoading = loading && allItems.isEmpty
            Group {
                if isInitialLoading {
                    loadingSkeleton
                        .transition(.opacity)
                } else if let loadError, allItems.isEmpty {
                    PolarErrorState(
                        title: PolarL10n.string("apple_settings.couldNotLoadNotificationsTitle", defaultValue: "Couldn't Load Notifications"),
                        message: loadError,
                        isRetrying: loading
                    ) {
                        Task { await loadEntries() }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .transition(.opacity)
                } else if allItems.isEmpty {
                    ScrollView {
                        PolarEmptyState(
                            icon: allCategoriesDisabled ? "bell.slash" : "bell",
                            title: emptyStateTitle,
                            message: emptyStateMessage,
                            actionTitle: PolarL10n.string("apple_settings.notificationSettingsAction", defaultValue: "Notification Settings"),
                            actionIcon: "gearshape"
                        ) {
                            openNotificationSettings()
                        }
                        .containerRelativeFrame(.vertical)
                    }
                    .refreshable { await loadEntries() }
                    .transition(.opacity)
                } else if groupedSections.isEmpty && filterUnreadOnly {
                    PolarEmptyState(
                        icon: "checkmark.circle",
                        title: L10n.Social.noNotifications,
                        message: PolarL10n.string("apple_settings.allNotificationsReadMessage", defaultValue: "All notifications have been marked as read."),
                        actionTitle: PolarL10n.string("apple_settings.showAllAction", defaultValue: "Show All")
                    ) {
                        filterUnreadOnly = false
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .transition(.opacity)
                } else {
                    List {
                        if let loadError {
                            Section {
                                PolarNoticeCard(
                                    icon: "exclamationmark.triangle.fill",
                                    title: PolarL10n.string("apple_settings.episodeUpdatesUnavailableTitle", defaultValue: "Episode Updates Unavailable"),
                                    message: loadError,
                                    tint: PolarColors.warning
                                ) {
                                    Button(L10n.Common.retry) {
                                        Task { await loadEntries() }
                                    }
                                    .polarText(.caption)
                                    .foregroundStyle(PolarColors.ink)
                                    .buttonStyle(.bordered)
                                    .tint(PolarColors.ink)
                                    .controlSize(.small)
                                }
                                .listRowInsets(EdgeInsets(top: 4, leading: 16, bottom: 4, trailing: 16))
                                .listRowBackground(Color.clear)
                                .listRowSeparator(.hidden)
                            }
                        }

                        if (unreadCount > 0 && unreadCount < allItems.count) || filterUnreadOnly {
                            Section {
                                filterHeader
                                    .listRowInsets(EdgeInsets(top: 4, leading: 16, bottom: 4, trailing: 16))
                                    .listRowBackground(Color.clear)
                                    .listRowSeparator(.hidden)
                            }
                        }

                        ForEach(groupedSections) { group in
                            Section {
                                ForEach(group.items) { item in
                                    let isRead = model.notifications.isRead(item.id)
                                    notificationRow(item)
                                        .listRowBackground(Color.clear)
                                        .listRowSeparatorTint(PolarColors.hairline)
                                        .swipeActions(edge: .leading, allowsFullSwipe: true) {
                                            if isRead {
                                                Button {
                                                    markUnread(item.id)
                                                } label: {
                                                    Label(PolarL10n.string("apple_settings.markUnreadAction", defaultValue: "Mark Unread"), systemImage: "envelope.badge")
                                                }
                                                .tint(accent)
                                            } else {
                                                Button {
                                                    markRead(item.id)
                                                    feedbackCount += 1
                                                } label: {
                                                    Label(PolarL10n.string("apple_settings.readSwipeAction", defaultValue: "Read"), systemImage: "envelope.open")
                                                }
                                                .tint(PolarColors.inkSecondary)
                                            }
                                        }
                                        .contextMenu {
                                            rowContextMenu(item, isRead: isRead)
                                        }
                                }
                            } header: {
                                Text(group.title)
                                    .polarText(.micro)
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                        }
                    }
                    .listStyle(.plain)
                    .scrollContentBackground(.hidden)
                    .id(polarL10n.layoutDirection)
                    .refreshable { await loadEntries() }
                    .transition(.opacity)
                }
            }
            .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: isInitialLoading)
            .background(PolarColors.sheet.ignoresSafeArea())
            .navigationTitle(L10n.Social.notifications)
            .navigationBarTitleDisplayMode(.inline)
            .navigationDestination(isPresented: $showingNotificationSettings) {
                NotificationsSettingsView(model: model)
            }
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    if !allItems.isEmpty {
                        Button {
                            markAllRead()
                        } label: {
                            Image(systemName: unreadCount == 0 ? "checkmark.circle" : "envelope.open")
                                .foregroundStyle(unreadCount == 0 ? PolarColors.inkTertiary : PolarColors.ink)
                        }
                        .disabled(unreadCount == 0)
                        .accessibilityLabel(L10n.Social.markAllRead)
                        .accessibilityIdentifier("notifications.markAllRead")
                        .help(L10n.Social.markAllRead)
                    }
                }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    Button {
                        openNotificationSettings()
                    } label: {
                        Image(systemName: "gearshape")
                            .foregroundStyle(PolarColors.ink)
                    }
                    .accessibilityLabel(PolarL10n.string("apple_settings.notificationSettingsAction", defaultValue: "Notification Settings"))
                    .accessibilityIdentifier("notifications.settings")
                    .help(PolarL10n.string("apple_settings.notificationSettingsAction", defaultValue: "Notification Settings"))

                    Button(L10n.Common.done) { dismiss() }
                        .polarText(.headline)
                        .foregroundStyle(PolarColors.ink)
                }
            }
            .onDisappear {
                if pendingRouteToNotificationSettings {
                    pendingRouteToNotificationSettings = false
                    let appModel = model
                    Task { @MainActor in
                        await Task.yield()
                        appModel.pendingSettingsRoute = "notifications"
                    }
                }
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
        .task(id: reloadKey) {
            await loadEntries()
        }
        .task(id: pendingCertKey) {
            guard activeLimit.isRestricted, let client = model.client, !loading else { return }
            await resolveViewingLimitCertifications(client: client)
        }
    }

    // MARK: - Subviews

    private var emptyStateTitle: String {
        allCategoriesDisabled
            ? PolarL10n.string("apple_settings.notificationsOffTitle", defaultValue: "Notifications Are Off")
            : PolarL10n.string("apple_settings.nothingNewYetTitle", defaultValue: "Nothing New Yet")
    }

    private var emptyStateMessage: String {
        if allCategoriesDisabled {
            return PolarL10n.string("apple_settings.notificationsAllOffMessage", defaultValue: "Turn on episode, season, or download alerts in Notification Settings to see updates here.")
        }
        if activeLimit.isRestricted && hiddenByLimitCount > 0 {
            return PolarL10n.string("apple_settings.notificationsHiddenByLimitMessage", defaultValue: "No new episodes or downloads match this profile's viewing limit.")
        }
        if model.notifications.scope == "started" {
            return PolarL10n.string("apple_settings.notificationsEmptyStartedMessage", defaultValue: "New episodes of shows you've started and completed offline downloads show up here.")
        }
        return PolarL10n.string("apple_settings.notificationsEmptyLibraryMessage", defaultValue: "New episodes of shows in your library and completed offline downloads show up here.")
    }

    private var filterHeader: some View {
        HStack(spacing: 8) {
            PolarChip(selected: !filterUnreadOnly) {
                filterUnreadOnly = false
                feedbackCount += 1
            } label: {
                filterChipContent(title: PolarL10n.string("apple_settings.allOption", defaultValue: "All"), count: allItems.count)
            }
            PolarChip(selected: filterUnreadOnly) {
                filterUnreadOnly = true
                feedbackCount += 1
            } label: {
                filterChipContent(title: PolarL10n.string("apple_settings.unreadFilterLabel", defaultValue: "Unread"), count: unreadCount)
            }
            Spacer(minLength: 0)
        }
    }

    private func filterChipContent(title: String, count: Int) -> some View {
        HStack(spacing: 6) {
            Text(title)
            if count > 0 {
                Text(PolarL10n.shared.formatNumber(count))
                    .font(.polar(.caption2, weight: .bold).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(PolarColors.fill3, in: Capsule())
            }
        }
    }

    private var loadingSkeleton: some View {
        ScrollView {
            VStack(spacing: 14) {
                ForEach(0..<5, id: \.self) { idx in
                    let base = idx * 4
                    HStack(spacing: 12) {
                        PolarSkeleton(cornerRadius: 0, staggerIndex: base)
                            .frame(width: 118, height: 68)
                        VStack(alignment: .leading, spacing: 8) {
                            PolarSkeleton(cornerRadius: 0, staggerIndex: base + 1)
                                .frame(width: 96, height: 14)
                            PolarSkeleton(cornerRadius: 0, staggerIndex: base + 2)
                                .frame(maxWidth: .infinity)
                                .frame(height: 12)
                            PolarSkeleton(cornerRadius: 0, staggerIndex: base + 3)
                                .frame(width: 72, height: 10)
                        }
                    }
                    .padding(.horizontal, PolarSpacing.md)
                }
            }
            .padding(.top, PolarSpacing.md)
        }
        .scrollDisabled(true)
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private func rowContextMenu(_ item: NotificationItem, isRead: Bool) -> some View {
        switch item.kind {
        case let .episode(entry):
            Button {
                markRead(item.id)
                openEpisodeShow(entry)
            } label: {
                Label(PolarL10n.string("apple_settings.openEpisodeAction", defaultValue: "Open Episode"), systemImage: "play.rectangle")
            }
        case let .download(dl):
            Button {
                markRead(item.id)
                openDownload(dl)
            } label: {
                Label(PolarL10n.string("apple_settings.openDownloadsAction", defaultValue: "Open Downloads"), systemImage: "arrow.down.circle")
            }
        }

        if isRead {
            Button {
                markUnread(item.id)
            } label: {
                Label(PolarL10n.string("apple_settings.markUnreadAction", defaultValue: "Mark Unread"), systemImage: "envelope.badge")
            }
        } else {
            Button {
                markRead(item.id)
                feedbackCount += 1
            } label: {
                Label(PolarL10n.string("apple_settings.markAsReadAction", defaultValue: "Mark as Read"), systemImage: "envelope.open")
            }
        }
    }

    @ViewBuilder
    private func notificationRow(_ item: NotificationItem) -> some View {
        let isUnread = !model.notifications.isRead(item.id)
        switch item.kind {
        case let .episode(entry):
            Button {
                markRead(item.id)
                openEpisodeShow(entry)
            } label: {
                episodeRowBody(entry, isUnread: isUnread)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(episodeAccessibilityLabel(entry, isUnread: isUnread))

        case let .download(dl):
            Button {
                markRead(item.id)
                openDownload(dl)
            } label: {
                downloadRowBody(dl, isUnread: isUnread)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(downloadAccessibilityLabel(dl, isUnread: isUnread))
        }
    }

    @ViewBuilder
    private func episodeRowBody(_ entry: CalendarEntryInfo, isUnread: Bool) -> some View {
        let isReturningPremiere = entry.season > 1 && entry.episode == 1
        let thumb = ZStack(alignment: .topLeading) {
            PolarImage(url: entry.thumbnail ?? entry.showBackground ?? entry.showPoster, maxPixelSize: 360)
                .frame(width: dynamicTypeSize.isAccessibilitySize ? 160 : 118, height: dynamicTypeSize.isAccessibilitySize ? 90 : 68)
                .clipShape(RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                )

            if isUnread {
                Circle()
                    .fill(accent)
                    .frame(width: 9, height: 9)
                    .overlay(Circle().stroke(PolarColors.sheet, lineWidth: 1.5))
                    .padding(5)
            }
        }

        let epCode = NotificationsManager.localizedEpisodeCode(season: Int(entry.season), episode: Int(entry.episode))
        let details = VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(
                    isReturningPremiere
                        ? PolarL10n.string("apple_settings.newSeasonBadge", defaultValue: "New Season")
                        : PolarL10n.string("apple_settings.newEpisodeBadge", defaultValue: "New Episode")
                )
                    .polarText(.headline)
                    .foregroundStyle(isUnread ? PolarColors.ink : PolarColors.inkSecondary)
                Spacer(minLength: 4)
                Text(formattedAirDateLabel(entry))
                    .polarText(.caption)
                    .monospacedDigit()
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            Text(
                entry.episodeTitle.map {
                    PolarL10n.format("apple_settings.notificationRowEpisodeWithTitle", defaultValue: "%1$@: %2$@ · %3$@", entry.showName, epCode, $0)
                } ?? PolarL10n.format("apple_settings.notificationRowEpisode", defaultValue: "%1$@: %2$@", entry.showName, epCode)
            )
                .polarText(.meta)
                .monospacedDigit()
                .foregroundStyle(isUnread ? PolarColors.inkSecondary : PolarColors.inkTertiary)
                .lineLimit(dynamicTypeSize.isAccessibilitySize ? 4 : 2)
        }

        Group {
            if dynamicTypeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 8) {
                    thumb
                    details
                }
            } else {
                HStack(spacing: 12) {
                    thumb
                    details
                    Spacer(minLength: 0)
                }
            }
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
    }

    @ViewBuilder
    private func downloadRowBody(_ dl: OfflineDownload, isUnread: Bool) -> some View {
        let thumb = ZStack(alignment: .topLeading) {
            PolarImage(url: dl.background ?? dl.poster, maxPixelSize: 300)
                .frame(width: dynamicTypeSize.isAccessibilitySize ? 160 : 118, height: dynamicTypeSize.isAccessibilitySize ? 90 : 68)
                .clipShape(RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: PolarRadii.episodeStill, style: .continuous)
                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                )

            if isUnread {
                Circle()
                    .fill(accent)
                    .frame(width: 9, height: 9)
                    .overlay(Circle().stroke(PolarColors.sheet, lineWidth: 1.5))
                    .padding(5)
            }
        }

        let details = VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(
                    dl.state == .done
                        ? PolarL10n.string("apple_settings.readyOfflineBadge", defaultValue: "Ready Offline")
                        : PolarL10n.string("apple_settings.downloadFailedBadge", defaultValue: "Download Failed")
                )
                    .polarText(.headline)
                    .foregroundStyle(dl.state == .failed ? PolarColors.danger : (isUnread ? PolarColors.ink : PolarColors.inkSecondary))
                Spacer(minLength: 4)
                Image(systemName: dl.state == .done ? "arrow.down.circle.fill" : "exclamationmark.circle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(dl.state == .done ? PolarColors.good : PolarColors.danger)
            }
            Text(dl.episodeSubtitle.map { "\(dl.name) · \($0)" } ?? dl.name)
                .polarText(.meta)
                .foregroundStyle(isUnread ? PolarColors.inkSecondary : PolarColors.inkTertiary)
                .lineLimit(dynamicTypeSize.isAccessibilitySize ? 4 : 2)
            HStack(spacing: 6) {
                Text(ByteCountFormatter.string(fromByteCount: Int64(dl.received), countStyle: .file))
                if let timestamp = formattedDownloadTimestamp(dl.addedAt) {
                    Text("·")
                    Text(timestamp)
                }
            }
            .polarText(.caption)
            .monospacedDigit()
            .foregroundStyle(PolarColors.inkTertiary)
        }

        Group {
            if dynamicTypeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 8) {
                    thumb
                    details
                }
            } else {
                HStack(spacing: 12) {
                    thumb
                    details
                    Spacer(minLength: 0)
                }
            }
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
    }

    // MARK: - Actions & Filtering

    private func loadEntries() async {
        model.notifications.syncPreferencesFromDefaults()
        referenceDate = Date()

        guard let client = model.client else {
            rawEntries = []
            loadError = model.startError.map { CoreDiagnostics.redact($0) }
                ?? PolarL10n.string("apple_settings.coreUnavailable", defaultValue: "Polarity core is unavailable.")
            loading = false
            return
        }

        loading = true
        loadError = nil

        let wantsEpisodes = model.notifications.episodesEnabled || model.notifications.seasonsEnabled
        var fetched: [CalendarEntryInfo] = []

        if wantsEpisodes {
            await model.refreshNotificationInbox()
            guard !Task.isCancelled else { return }
            fetched = model.recentNotificationEpisodes

            // `PolarClient.calendarEpisodes` returns `[]` when per-show metadata calls fail.
            // Probe up to 3 followed series via throwing `client.meta` so offline/network errors
            // surface a real `PolarErrorState` instead of falsely displaying "Nothing New Yet".
            if fetched.isEmpty {
                let probeIDs = followedSeriesProbeIDs()
                if !probeIDs.isEmpty,
                   let probeFailure = await probeSeriesMetadataFailure(ids: probeIDs, client: client) {
                    guard !Task.isCancelled else { return }
                    loadError = probeFailure
                }
            }
        }

        guard !Task.isCancelled else { return }
        rawEntries = fetched

        if activeLimit.isRestricted {
            await resolveViewingLimitCertifications(client: client)
            guard !Task.isCancelled else { return }
        }

        loading = false
    }

    private func followedSeriesProbeIDs(limit: Int = 3) -> [String] {
        var seen: Set<String> = []
        var ids: [String] = []
        func appendIfSeries(_ id: String, kind: String) {
            guard kind == "series", !id.isEmpty, !id.hasPrefix("local:"), seen.insert(id).inserted else { return }
            ids.append(id)
        }
        for item in model.continueWatching {
            appendIfSeries(item.metaId, kind: item.kind)
            if ids.count >= limit { return ids }
        }
        if model.notifications.scope != "started" {
            for item in model.library {
                appendIfSeries(item.id, kind: item.kind)
                if ids.count >= limit { return ids }
            }
        }
        for item in model.watchHistory {
            appendIfSeries(item.metaId, kind: item.kind)
            if ids.count >= limit { return ids }
        }
        return ids
    }

    private func probeSeriesMetadataFailure(ids: [String], client: PolarClient) async -> String? {
        var lastFailure: String?
        for id in ids {
            guard !Task.isCancelled else { return nil }
            do {
                _ = try await client.meta(kind: "series", id: id)
                return nil
            } catch {
                lastFailure = CoreDiagnostics.redact(error.localizedDescription)
            }
        }
        return lastFailure
            ?? PolarL10n.string("apple_settings.couldNotCheckNewEpisodesError", defaultValue: "Couldn't check for new episodes. Check your connection and try again.")
    }

    private func resolveViewingLimitCertifications(client: PolarClient) async {
        var pending: [(id: String, name: String, kind: String)] = []
        var seen: Set<String> = []
        var updated = resolvedCertifications

        func consider(id: String, name: String, kind: String) {
            guard !id.isEmpty, !id.hasPrefix("local:"), seen.insert(id).inserted else { return }
            if let existing = updated[id] {
                _ = existing
                return
            }
            if let cached = ViewingLimitCertificationResolver.shared.cachedCertification(for: id),
               let cert = cached {
                updated[id] = .known(cert)
                return
            }
            pending.append((id: id, name: name, kind: kind))
        }

        for entry in preferenceFilteredEpisodes {
            consider(id: entry.showId, name: entry.showName, kind: "series")
        }
        for dl in preferenceFilteredDownloads {
            consider(id: dl.metaId, name: dl.name, kind: dl.kind)
        }

        if !pending.isEmpty {
            await withTaskGroup(of: (String, String?).self) { group in
                for item in pending {
                    group.addTask {
                        let cert = await ViewingLimitCertificationResolver.shared.resolveCertification(
                            id: item.id,
                            name: item.name,
                            kind: item.kind,
                            client: client,
                            allowNetworkRatings: true
                        )
                        return (item.id, cert)
                    }
                }
                for await (id, cert) in group {
                    updated[id] = cert.map(CertResolution.known) ?? .unrated
                }
            }
        }

        guard !Task.isCancelled else { return }
        resolvedCertifications = updated
    }

    private func openEpisodeShow(_ entry: CalendarEntryInfo) {
        let card = Card(
            id: entry.showId,
            kind: "series",
            name: entry.showName,
            poster: entry.showPoster,
            background: entry.showBackground,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
        let targetDrawer = drawer
        let season = Int(entry.season)
        let episode = Int(entry.episode)
        let videoId = entry.videoId
        dismiss()
        if let targetDrawer {
            Task { @MainActor in
                await Task.yield()
                targetDrawer.open(
                    card: card,
                    initialSeason: season,
                    initialEpisode: episode,
                    initialVideoId: videoId
                )
            }
        }
    }

    private func openDownload(_ dl: OfflineDownload) {
        model.pendingLibrarySection = "Downloads"
        model.selectedTab = .library
        dismiss()
    }

    private func openNotificationSettings() {
        if let onOpenSettings {
            pendingRouteToNotificationSettings = true
            onOpenSettings()
            dismiss()
        } else {
            showingNotificationSettings = true
        }
    }

    private func markRead(_ id: String) {
        model.notifications.markRead(id)
    }

    private func markUnread(_ id: String) {
        model.notifications.markUnread(id)
        feedbackCount += 1
    }

    private func markAllRead() {
        model.notifications.markAllRead(allItems.map(\.id))
        feedbackCount += 1
    }

    // MARK: - Formatting

    private func formattedAirDateLabel(_ entry: CalendarEntryInfo) -> String {
        switch entry.dayOffset {
        case 0:
            return PolarL10n.string("apple_settings.todayLabel", defaultValue: "Today")
        case -1:
            return PolarL10n.string("apple_settings.yesterdayLabel", defaultValue: "Yesterday")
        default:
            if let formatted = Self.shortMonthDay(from: entry.airDate) {
                return formatted
            }
            let days = Int(-entry.dayOffset)
            return PolarL10n.format(
                "apple_settings.daysAgoShort",
                defaultValue: "%1$lldd ago",
                Int64(days)
            )
        }
    }

    @MainActor
    private static func shortMonthDay(from isoDate: String) -> String? {
        let parts = isoDate.split(separator: "-")
        guard parts.count == 3,
              let year = Int(parts[0]),
              let month = Int(parts[1]),
              let day = Int(parts[2]) else {
            return nil
        }
        var comps = DateComponents()
        comps.year = year
        comps.month = month
        comps.day = day
        guard let date = Calendar.current.date(from: comps) else { return nil }
        return date.formatted(Date.FormatStyle(locale: PolarL10n.shared.locale).month(.abbreviated).day())
    }

    private func formattedDownloadTimestamp(_ addedAtRaw: UInt64) -> String? {
        guard addedAtRaw > 0 else { return nil }
        let seconds = addedAtRaw > 10_000_000_000 ? Double(addedAtRaw) / 1000.0 : Double(addedAtRaw)
        let date = Date(timeIntervalSince1970: seconds)
        let elapsed = referenceDate.timeIntervalSince(date)
        if elapsed < 30 {
            return PolarL10n.string("apple_settings.justNow", defaultValue: "Just now")
        }
        return PolarL10n.shared.formatRelativeDate(date, relativeTo: referenceDate)
    }

    private func downloadAccessibilityLabel(_ dl: OfflineDownload, isUnread: Bool) -> String {
        switch (isUnread, dl.state == .done) {
        case (true, true):
            PolarL10n.format("apple_settings.unreadDownloadReadyAccessibility", defaultValue: "Unread. Download ready: %1$@", dl.name)
        case (true, false):
            PolarL10n.format("apple_settings.unreadDownloadFailedAccessibility", defaultValue: "Unread. Download failed: %1$@", dl.name)
        case (false, true):
            PolarL10n.format("apple_settings.downloadReadyAccessibility", defaultValue: "Download ready: %1$@", dl.name)
        case (false, false):
            PolarL10n.format("apple_settings.downloadFailedAccessibility", defaultValue: "Download failed: %1$@", dl.name)
        }
    }

    private func episodeAccessibilityLabel(_ entry: CalendarEntryInfo, isUnread: Bool) -> String {
        let kind = (entry.season > 1 && entry.episode == 1)
            ? PolarL10n.string("apple_settings.newSeasonBadge", defaultValue: "New Season")
            : PolarL10n.string("apple_settings.newEpisodeBadge", defaultValue: "New Episode")
        let airLabel = formattedAirDateLabel(entry)
        if let epTitle = entry.episodeTitle, !epTitle.isEmpty {
            return isUnread
                ? PolarL10n.format(
                    "apple_settings.unreadEpisodeWithTitleAccessibility",
                    defaultValue: "Unread. %1$@ of %2$@, Season %3$lld Episode %4$lld, %5$@, %6$@",
                    kind,
                    entry.showName,
                    Int64(entry.season),
                    Int64(entry.episode),
                    epTitle,
                    airLabel
                )
                : PolarL10n.format(
                    "apple_settings.episodeWithTitleAccessibility",
                    defaultValue: "%1$@ of %2$@, Season %3$lld Episode %4$lld, %5$@, %6$@",
                    kind,
                    entry.showName,
                    Int64(entry.season),
                    Int64(entry.episode),
                    epTitle,
                    airLabel
                )
        }
        return isUnread
            ? PolarL10n.format(
                "apple_settings.unreadEpisodeAccessibility",
                defaultValue: "Unread. %1$@ of %2$@, Season %3$lld Episode %4$lld, %5$@",
                kind,
                entry.showName,
                Int64(entry.season),
                Int64(entry.episode),
                airLabel
            )
            : PolarL10n.format(
                "apple_settings.episodeAccessibility",
                defaultValue: "%1$@ of %2$@, Season %3$lld Episode %4$lld, %5$@",
                kind,
                entry.showName,
                Int64(entry.season),
                Int64(entry.episode),
                airLabel
            )
    }
}
