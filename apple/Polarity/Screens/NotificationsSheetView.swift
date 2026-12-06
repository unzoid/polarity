import PolarKit
import SwiftUI

/// The bell (`src/phone/NotificationsSheet.tsx`): grouped notifications for newly aired episodes
/// of followed shows and completed/failed offline downloads, with read/unread tracking, Mark All Read,
/// swipe actions, deep-link tap handling, and light/dark theme fidelity.
struct NotificationsSheetView: View {
    @Bindable var model: AppModel
    var onOpenSettings: (() -> Void)? = nil
    @Environment(\.dismiss) private var dismiss
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.polarAccent) private var accent

    @State private var entries: [CalendarEntryInfo] = []
    @State private var loading = true
    @State private var loadError: String?
    @State private var filterUnreadOnly = false
    @State private var feedbackCount = 0

    private enum NotificationItem: Identifiable {
        case episode(CalendarEntryInfo)
        case download(OfflineDownload)

        var id: String {
            switch self {
            case let .episode(e): "ep:\(e.videoId)"
            case let .download(d): "dl:\(d.id):\(d.state)"
            }
        }
    }

    private struct NotificationGroup: Identifiable {
        let id: String
        let title: String
        let items: [NotificationItem]
    }

    private var downloadAlertItems: [NotificationItem] {
        model.downloads
            .filter { $0.state == .done || $0.state == .failed }
            .sorted { $0.addedAt > $1.addedAt }
            .prefix(5)
            .map { .download($0) }
    }

    private var allItems: [NotificationItem] {
        entries.map { .episode($0) } + downloadAlertItems
    }

    private var unreadCount: Int {
        allItems.filter { !model.notifications.isRead($0.id) }.count
    }

    private var groupedSections: [NotificationGroup] {
        func keep(_ item: NotificationItem) -> Bool {
            !filterUnreadOnly || !model.notifications.isRead(item.id)
        }

        let today = entries.filter { $0.dayOffset == 0 }.map(NotificationItem.episode).filter(keep)
        let yesterday = entries.filter { $0.dayOffset == -1 }.map(NotificationItem.episode).filter(keep)
        let earlier = entries.filter { $0.dayOffset <= -2 }.map(NotificationItem.episode).filter(keep)
        let downloads = downloadAlertItems.filter(keep)

        var groups: [NotificationGroup] = []
        if !today.isEmpty {
            groups.append(NotificationGroup(id: "today", title: "Today", items: today))
        }
        if !yesterday.isEmpty {
            groups.append(NotificationGroup(id: "yesterday", title: "Yesterday", items: yesterday))
        }
        if !earlier.isEmpty {
            groups.append(NotificationGroup(id: "earlier", title: "Earlier This Week", items: earlier))
        }
        if !downloads.isEmpty {
            groups.append(NotificationGroup(id: "downloads", title: "Offline Downloads", items: downloads))
        }
        return groups
    }

    var body: some View {
        NavigationStack {
            Group {
                if loading && allItems.isEmpty {
                    loadingSkeleton
                } else if let loadError, allItems.isEmpty {
                    PolarErrorState(
                        title: "Couldn't Load Notifications",
                        message: loadError
                    ) {
                        Task { await loadEntries() }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if allItems.isEmpty {
                    PolarEmptyState(
                        icon: "bell",
                        title: "Nothing New Yet",
                        message: "New episodes of shows in your library and completed offline downloads show up here.",
                        actionTitle: "Notification Settings",
                        actionIcon: "gearshape"
                    ) {
                        if let onOpenSettings {
                            onOpenSettings()
                            dismiss()
                        } else {
                            dismiss()
                            model.showingSettings = true
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if groupedSections.isEmpty && filterUnreadOnly {
                    PolarEmptyState(
                        icon: "checkmark.circle",
                        title: "You're All Caught Up",
                        message: "All notifications have been marked as read.",
                        actionTitle: "Show All"
                    ) {
                        filterUnreadOnly = false
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    List {
                        if unreadCount > 0 && unreadCount < allItems.count {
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
                                    notificationRow(item)
                                        .listRowBackground(Color.clear)
                                        .listRowSeparator(.hidden)
                                        .swipeActions(edge: .leading, allowsFullSwipe: true) {
                                            if !model.notifications.isRead(item.id) {
                                                Button {
                                                    markRead(item.id)
                                                    feedbackCount += 1
                                                } label: {
                                                    Label("Read", systemImage: "envelope.open")
                                                }
                                                .tint(PolarColors.inkSecondary)
                                            }
                                        }
                                }
                            } header: {
                                Text(group.title)
                                    .font(.polar(.caption, weight: .bold))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .textCase(.uppercase)
                            }
                        }
                    }
                    .listStyle(.plain)
                    .scrollContentBackground(.hidden)
                    .refreshable { await loadEntries() }
                }
            }
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle("Notifications")
            .navigationBarTitleDisplayMode(.inline)
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    if !allItems.isEmpty {
                        Button("Mark All Read") {
                            markAllRead()
                        }
                        .foregroundStyle(unreadCount == 0 ? PolarColors.inkTertiary : PolarColors.ink)
                        .disabled(unreadCount == 0)
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
        .task { await loadEntries() }
    }

    // MARK: - Subviews

    private var filterHeader: some View {
        HStack(spacing: 8) {
            filterChip(title: "All", count: allItems.count, active: !filterUnreadOnly) {
                filterUnreadOnly = false
            }
            filterChip(title: "Unread", count: unreadCount, active: filterUnreadOnly) {
                filterUnreadOnly = true
            }
            Spacer()
        }
    }

    private func filterChip(title: String, count: Int, active: Bool, action: @escaping () -> Void) -> some View {
        Button {
            action()
            feedbackCount += 1
        } label: {
            HStack(spacing: 5) {
                Text(title)
                if count > 0 {
                    Text("\(count)")
                        .font(.polar(.caption2, weight: .bold).monospacedDigit())
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1)
                        .background(
                            active ? PolarColors.pillInk.opacity(0.16) : PolarColors.hairline,
                            in: Capsule()
                        )
                }
            }
            .font(.polar(.caption, weight: .semibold))
            .foregroundStyle(active ? PolarColors.pillInk : PolarColors.inkSecondary)
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
            .background(Capsule().fill(active ? PolarColors.pillLight : PolarColors.surfaceElevated))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    private var loadingSkeleton: some View {
        ScrollView {
            VStack(spacing: 14) {
                ForEach(0..<5, id: \.self) { _ in
                    HStack(spacing: 12) {
                        PolarSkeleton(cornerRadius: 8)
                            .frame(width: 118, height: 68)
                        VStack(alignment: .leading, spacing: 8) {
                            PolarSkeleton(cornerRadius: 4)
                                .frame(width: 90, height: 14)
                            PolarSkeleton(cornerRadius: 4)
                                .frame(maxWidth: .infinity)
                                .frame(height: 12)
                            PolarSkeleton(cornerRadius: 4)
                                .frame(width: 70, height: 10)
                        }
                    }
                    .padding(.horizontal, PolarSpacing.md)
                }
            }
            .padding(.top, PolarSpacing.md)
        }
    }

    @ViewBuilder
    private func notificationRow(_ item: NotificationItem) -> some View {
        let isUnread = !model.notifications.isRead(item.id)
        switch item {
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
            .accessibilityLabel("\(isUnread ? "Unread. " : "")\(dl.state == .done ? "Download ready" : "Download failed"): \(dl.name)")
        }
    }

    @ViewBuilder
    private func episodeRowBody(_ entry: CalendarEntryInfo, isUnread: Bool) -> some View {
        let thumb = ZStack(alignment: .topLeading) {
            PolarImage(url: entry.thumbnail ?? entry.showBackground ?? entry.showPoster, maxPixelSize: 360)
                .frame(width: dynamicTypeSize.isAccessibilitySize ? 160 : 118, height: dynamicTypeSize.isAccessibilitySize ? 90 : 68)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                )

            if isUnread {
                Circle()
                    .fill(accent)
                    .frame(width: 9, height: 9)
                    .overlay(Circle().stroke(PolarColors.canvas, lineWidth: 1.5))
                    .padding(5)
            }
        }

        let details = VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                Text("New Episode")
                    .font(.polar(.subheadline, weight: .bold))
                    .foregroundStyle(isUnread ? PolarColors.ink : PolarColors.inkSecondary)
                Spacer(minLength: 4)
                Text(relativeDayText(entry.dayOffset))
                    .font(.polar(.caption2).monospacedDigit())
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            Text("\(entry.showName): S\(entry.season) E\(entry.episode)\(entry.episodeTitle.map { " · \($0)" } ?? "")")
                .font(.polar(.footnote))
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
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                )

            if isUnread {
                Circle()
                    .fill(accent)
                    .frame(width: 9, height: 9)
                    .overlay(Circle().stroke(PolarColors.canvas, lineWidth: 1.5))
                    .padding(5)
            }
        }

        let details = VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                Text(dl.state == .done ? "Ready Offline" : "Download Failed")
                    .font(.polar(.subheadline, weight: .bold))
                    .foregroundStyle(dl.state == .failed ? .red : (isUnread ? PolarColors.ink : PolarColors.inkSecondary))
                Spacer(minLength: 4)
                Image(systemName: dl.state == .done ? "arrow.down.circle.fill" : "exclamationmark.circle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(dl.state == .done ? .green : .red)
            }
            Text(dl.episodeSubtitle.map { "\(dl.name) · \($0)" } ?? dl.name)
                .font(.polar(.footnote))
                .foregroundStyle(isUnread ? PolarColors.inkSecondary : PolarColors.inkTertiary)
                .lineLimit(dynamicTypeSize.isAccessibilitySize ? 4 : 2)
            Text(ByteCountFormatter.string(fromByteCount: Int64(dl.received), countStyle: .file))
                .font(.polar(.caption2).monospacedDigit())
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

    // MARK: - Actions & Persistence

    private func loadEntries() async {
        guard let client = model.client else {
            loadError = "Polarity core is unavailable."
            loading = false
            return
        }
        loading = true
        loadError = nil
        let all = await client.calendarEpisodes(includeAll: true)
        entries = all
            .filter { $0.dayOffset <= 0 && $0.dayOffset >= -7 }
            .sorted { $0.dayOffset > $1.dayOffset }
        loading = false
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
        dismiss()
        if let targetDrawer {
            Task { @MainActor in
                await Task.yield()
                targetDrawer.open(card: card)
            }
        }
    }

    private func openDownload(_ dl: OfflineDownload) {
        model.pendingLibrarySection = "Downloads"
        model.selectedTab = .library
        dismiss()
    }

    private func markRead(_ id: String) {
        model.notifications.markRead(id)
    }

    private func markAllRead() {
        model.notifications.markAllRead(allItems.map(\.id))
        feedbackCount += 1
    }

    private func relativeDayText(_ offset: Int32) -> String {
        switch offset {
        case 0: return "Today"
        case -1: return "Yesterday"
        default: return "\(-offset) days ago"
        }
    }

    private func episodeAccessibilityLabel(_ entry: CalendarEntryInfo, isUnread: Bool) -> String {
        let prefix = isUnread ? "Unread. " : ""
        let epTitle = entry.episodeTitle.map { ", \($0)" } ?? ""
        return "\(prefix)New Episode of \(entry.showName), Season \(entry.season) Episode \(entry.episode)\(epTitle), \(relativeDayText(entry.dayOffset))"
    }
}
