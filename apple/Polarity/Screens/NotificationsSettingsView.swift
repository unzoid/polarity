import PolarKit
import SwiftUI
import UIKit

/// Native iOS `UNUserNotificationCenter` settings for upcoming episode & season reminders
/// (up to 60 pending) and offline download completion alerts.
struct NotificationsSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accentColor
    @Environment(\.polarL10n) private var polarL10n
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var scenePhase

    @State private var refreshing = false
    @State private var confirmingClear = false
    @State private var statusNotice: String?

    private var showsNotificationsOn: Bool {
        model.notifications.episodesEnabled || model.notifications.seasonsEnabled
    }

    private var scopeTitle: String {
        switch model.notifications.scope {
        case "started":
            PolarL10n.string("apple_settings.scopeStartedShows", defaultValue: "Only Shows I've Started")
        default:
            PolarL10n.string("apple_settings.scopeEverythingMyList", defaultValue: "Everything in My List")
        }
    }

    private var pacingTitle: String {
        switch model.notifications.pacing {
        case "quiet":
            PolarL10n.string("apple_settings.pacingQuiet", defaultValue: "Quiet")
        case "all":
            PolarL10n.string("apple_settings.allOption", defaultValue: "All")
        default:
            PolarL10n.string("apple_settings.pacingBalanced", defaultValue: "Balanced")
        }
    }

    var body: some View {
        List {
            if let statusNotice {
                Section {
                    PolarNoticeCard(
                        icon: "checkmark.circle.fill",
                        message: statusNotice,
                        tint: PolarColors.good
                    ) {
                        Button {
                            self.statusNotice = nil
                        } label: {
                            Image(systemName: "xmark")
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(PolarL10n.string("apple_settings.dismissNotice", defaultValue: "Dismiss notice"))
                    }
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                }
            }

            if model.notifications.permission == .denied {
                Section {
                    VStack(alignment: .leading, spacing: 12) {
                        PolarNoticeCard(
                            icon: "bell.slash.fill",
                            title: PolarL10n.string("apple_settings.notificationsOffTitle", defaultValue: "Notifications Are Off"),
                            message: PolarL10n.string("apple_settings.notificationsDeniedMessage", defaultValue: "Notifications are turned off for Polarity in iOS Settings. Turn them on there to receive episode and download alerts."),
                            tint: PolarColors.warning
                        )

                        Button {
                            if let url = URL(string: UIApplication.openSettingsURLString) {
                                openURL(url)
                            }
                        } label: {
                            Label(PolarL10n.string("apple_settings.openIosSettingsAction", defaultValue: "Open iOS Settings"), systemImage: "gear")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(PolarPrimaryPillButtonStyle())
                    }
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                }
            }

            Section {
                HStack(spacing: 12) {
                    PolarMonochromeIconTile("bell.badge")
                    Text(PolarL10n.string("apple_settings.systemPermissionLabel", defaultValue: "System Permission"))
                        .polarText(.body)
                        .foregroundStyle(PolarColors.ink)
                    Spacer(minLength: 8)
                    Text(model.notifications.permission.localizedLabel)
                        .polarText(.caption)
                        .foregroundStyle(permissionColor)
                }
                .polarGroupedRow()

                if model.notifications.permission == .notDetermined {
                    Button {
                        Task { await requestAndRefresh() }
                    } label: {
                        HStack(spacing: 12) {
                            PolarMonochromeIconTile("bell.badge.fill")
                            Text(PolarL10n.string("apple_settings.allowNotificationsAction", defaultValue: "Allow Notifications"))
                                .polarText(.headline)
                                .foregroundStyle(PolarColors.ink)
                        }
                    }
                    .polarGroupedRow()
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.permissionHeader", defaultValue: "Permission"))
            }

            Section {
                Toggle(isOn: Binding(
                    get: { model.notifications.episodesEnabled },
                    set: { enabled in
                        model.notifications.episodesEnabled = enabled
                        Task {
                            if enabled && model.notifications.permission == .notDetermined {
                                _ = await model.notifications.requestPermission()
                            }
                            if let client = model.client {
                                await model.notifications.refreshUpcomingSchedule(using: client)
                            }
                        }
                    }
                )) {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("tv")
                        Text(PolarL10n.string("apple_settings.newEpisodesToggle", defaultValue: "New Episodes"))
                            .polarText(.body)
                            .foregroundStyle(PolarColors.ink)
                    }
                }
                .tint(accentColor)
                .polarGroupedRow()

                Toggle(isOn: Binding(
                    get: { model.notifications.seasonsEnabled },
                    set: { enabled in
                        model.notifications.seasonsEnabled = enabled
                        Task {
                            if enabled && model.notifications.permission == .notDetermined {
                                _ = await model.notifications.requestPermission()
                            }
                            if let client = model.client {
                                await model.notifications.refreshUpcomingSchedule(using: client)
                            }
                        }
                    }
                )) {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("sparkles")
                        Text(PolarL10n.string("apple_settings.newSeasonsToggle", defaultValue: "New Seasons"))
                            .polarText(.body)
                            .foregroundStyle(PolarColors.ink)
                    }
                }
                .tint(accentColor)
                .polarGroupedRow()

                SettingsMenuPickerRow(
                    selection: Binding(
                        get: { model.notifications.scope },
                        set: { newScope in
                            model.notifications.scope = newScope
                            rescheduleIfPermitted()
                        }
                    ),
                    selectedTitle: scopeTitle,
                    valueColor: PolarColors.inkSecondary
                ) {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("line.3.horizontal.decrease.circle")
                        Text(PolarL10n.string("apple_settings.showsToFollowLabel", defaultValue: "Shows to Follow"))
                            .polarText(.body)
                            .foregroundStyle(PolarColors.ink)
                    }
                } content: {
                    Text(PolarL10n.string("apple_settings.scopeEverythingMyList", defaultValue: "Everything in My List")).tag("library")
                    Text(PolarL10n.string("apple_settings.scopeStartedShows", defaultValue: "Only Shows I've Started")).tag("started")
                }
                .disabled(!showsNotificationsOn)
                .opacity(showsNotificationsOn ? 1 : 0.45)
                .polarGroupedRow()

                SettingsMenuPickerRow(
                    selection: Binding(
                        get: { model.notifications.pacing },
                        set: { newPacing in
                            model.notifications.pacing = newPacing
                            rescheduleIfPermitted()
                        }
                    ),
                    selectedTitle: pacingTitle,
                    valueColor: PolarColors.inkSecondary
                ) {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("slider.horizontal.3")
                        Text(PolarL10n.string("apple_settings.notificationPaceLabel", defaultValue: "Notification Pace"))
                            .polarText(.body)
                            .foregroundStyle(PolarColors.ink)
                    }
                } content: {
                    Text(PolarL10n.string("apple_settings.pacingQuiet", defaultValue: "Quiet")).tag("quiet")
                    Text(PolarL10n.string("apple_settings.pacingBalanced", defaultValue: "Balanced")).tag("balanced")
                    Text(PolarL10n.string("apple_settings.allOption", defaultValue: "All")).tag("all")
                }
                .disabled(!showsNotificationsOn)
                .opacity(showsNotificationsOn ? 1 : 0.45)
                .polarGroupedRow()
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.showsSectionHeader", defaultValue: "Shows"))
            } footer: {
                Text(PolarL10n.string("apple_settings.showsNotificationsFooter", defaultValue: "Balanced: up to 1/day, 5/week · Quiet: up to 3/week. Episodes with a listed air date are announced on time even when Polarity is closed."))
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.inkSecondary)
            }

            Section {
                Toggle(isOn: Binding(
                    get: { model.notifications.downloadsEnabled },
                    set: { enabled in
                        model.notifications.downloadsEnabled = enabled
                        if enabled && model.notifications.permission == .notDetermined {
                            Task { await requestAndRefresh() }
                        }
                    }
                )) {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("arrow.down.circle")
                        Text(PolarL10n.string("apple_settings.downloadAlertsToggle", defaultValue: "Download Finished & Failed Alerts"))
                            .polarText(.body)
                            .foregroundStyle(PolarColors.ink)
                    }
                }
                .tint(accentColor)
                .polarGroupedRow()
            } header: {
                PolarGroupedSectionHeader(L10n.Library.downloads)
            }

            Section {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("clock")
                        Text(PolarL10n.string("apple_settings.pendingRemindersLabel", defaultValue: "Pending Reminders"))
                            .polarText(.body)
                            .foregroundStyle(PolarColors.ink)
                        Spacer(minLength: 8)
                        Text(
                            PolarL10n.format(
                                "apple_settings.pendingRemindersRatio",
                                defaultValue: "%1$lld / %2$lld",
                                Int64(model.notifications.scheduledCount),
                                Int64(60)
                            )
                        )
                            .polarText(.caption)
                            .foregroundStyle(PolarColors.inkSecondary)
                            .monospacedDigit()
                    }
                    ProgressView(value: Double(min(model.notifications.scheduledCount, 60)), total: 60)
                        .tint(accentColor)
                }
                .padding(.vertical, 2)
                .polarGroupedRow()

                Button {
                    Task { await refreshSchedule() }
                } label: {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("arrow.clockwise")
                        Text(PolarL10n.string("apple_settings.refreshEpisodeScheduleAction", defaultValue: "Refresh Episode Schedule"))
                            .polarText(.body)
                            .foregroundStyle(
                                (refreshing || model.notifications.permission != .granted || !showsNotificationsOn)
                                    ? PolarColors.inkTertiary
                                    : PolarColors.ink
                            )
                        Spacer(minLength: 8)
                        if refreshing {
                            ProgressView()
                                .tint(PolarColors.ink)
                        }
                    }
                }
                .disabled(refreshing || model.notifications.permission != .granted || !showsNotificationsOn)
                .polarGroupedRow()

                if model.notifications.scheduledCount > 0 {
                    Button(role: .destructive) {
                        confirmingClear = true
                    } label: {
                        HStack(spacing: 12) {
                            PolarMonochromeIconTile("trash", tint: PolarColors.danger)
                            Text(PolarL10n.string("apple_settings.clearScheduledRemindersAction", defaultValue: "Clear Scheduled Reminders"))
                                .polarText(.body)
                                .foregroundStyle(PolarColors.danger)
                        }
                    }
                    .polarGroupedRow()
                }
            } header: {
                PolarGroupedSectionHeader(L10n.Anime.schedule)
            } footer: {
                Text(PolarL10n.string("apple_settings.scheduleRemindersFooter", defaultValue: "iOS allows up to 60 scheduled episode reminders at once from your My List and Continue Watching shows."))
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .tint(PolarColors.ink)
        .navigationTitle(L10n.Settings.Section.notifications)
        .confirmationDialog(
            PolarL10n.string("apple_settings.clearScheduledRemindersConfirmTitle", defaultValue: "Clear Scheduled Reminders?"),
            isPresented: $confirmingClear,
            titleVisibility: .visible
        ) {
            Button(
                PolarL10n.format("apple_settings.clearAllCountAction", defaultValue: "Clear All (%1$lld)", Int64(model.notifications.scheduledCount)),
                role: .destructive
            ) {
                model.notifications.clearPending()
                statusNotice = PolarL10n.string("apple_settings.clearedRemindersNotice", defaultValue: "Cleared scheduled episode reminders.")
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        } message: {
            Text(PolarL10n.string("apple_settings.clearScheduledRemindersConfirmMessage", defaultValue: "Removes all pending local episode alerts until you refresh the schedule again."))
        }
        .task {
            model.notifications.syncPreferencesFromDefaults()
            await model.notifications.refreshStatus()
        }
        .onChange(of: scenePhase) { _, phase in
            guard phase == .active else { return }
            Task {
                model.notifications.syncPreferencesFromDefaults()
                let before = model.notifications.permission
                await model.notifications.refreshStatus()
                if before != .granted && model.notifications.permission == .granted,
                   showsNotificationsOn,
                   let client = model.client {
                    await model.notifications.refreshUpcomingSchedule(using: client)
                }
            }
        }
    }

    private var permissionColor: Color {
        switch model.notifications.permission {
        case .granted: PolarColors.good
        case .denied: PolarColors.warning
        case .notDetermined: PolarColors.inkSecondary
        }
    }

    private func rescheduleIfPermitted() {
        guard model.notifications.permission == .granted, let client = model.client else { return }
        Task {
            await model.notifications.refreshUpcomingSchedule(using: client)
        }
    }

    private func requestAndRefresh() async {
        let granted = await model.notifications.requestPermission()
        if granted == .granted, let client = model.client {
            await model.notifications.refreshUpcomingSchedule(using: client)
            statusNotice = PolarL10n.string("apple_settings.notificationsEnabledNotice", defaultValue: "Notifications enabled.")
        }
    }

    private func refreshSchedule() async {
        guard let client = model.client else { return }
        refreshing = true
        statusNotice = nil
        await model.notifications.refreshUpcomingSchedule(using: client)
        let count = model.notifications.scheduledCount
        statusNotice = PolarL10n.format(
            "apple_settings.scheduledRemindersCountNotice",
            defaultValue: count == 1 ? "Scheduled %1$lld upcoming reminder." : "Scheduled %1$lld upcoming reminders.",
            Int64(count)
        )
        refreshing = false
    }
}
