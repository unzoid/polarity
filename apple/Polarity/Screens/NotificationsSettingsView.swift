import PolarKit
import SwiftUI
import UIKit

/// Native iOS `UNUserNotificationCenter` settings for upcoming episode & season reminders
/// (up to 60 pending) and offline download completion alerts.
struct NotificationsSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var scenePhase

    @State private var refreshing = false
    @State private var confirmingClear = false
    @State private var statusNotice: String?

    @AppStorage("polarity.notifications.seasons.v1") private var seasonsEnabled = true
    @AppStorage("polarity.notifications.scope.v1") private var notifyScope = "library"
    @AppStorage("polarity.notifications.pacing.v1") private var notifyPacing = "balanced"

    private var showsNotificationsOn: Bool {
        model.notifications.episodesEnabled || seasonsEnabled
    }

    var body: some View {
        List {
            if let statusNotice {
                Section {
                    Label(statusNotice, systemImage: "checkmark.circle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(.green)
                }
            }

            Section {
                LabeledContent("System Permission") {
                    Text(model.notifications.permission.rawValue)
                        .foregroundStyle(permissionColor)
                        .fontWeight(.medium)
                }

                if model.notifications.permission == .notDetermined {
                    Button {
                        Task { await requestAndRefresh() }
                    } label: {
                        Label("Allow Notifications", systemImage: "bell.badge.fill")
                            .fontWeight(.semibold)
                    }
                } else if model.notifications.permission == .denied {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Notifications are turned off for Polarity in iOS Settings. Turn them on there to receive episode and download alerts.")
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                        Button {
                            if let url = URL(string: UIApplication.openSettingsURLString) {
                                openURL(url)
                            }
                        } label: {
                            Label("Open iOS Settings", systemImage: "gear")
                                .font(.polar(.subheadline, weight: .semibold))
                        }
                        .buttonStyle(PolarPrimaryPillButtonStyle())
                    }
                    .padding(.vertical, 2)
                }
            } header: {
                Text("Permission")
            }

            Section {
                Toggle("New Episodes", isOn: Binding(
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
                ))
                .tint(model.settings.resolvedAccentColor)

                Toggle("New Seasons", isOn: Binding(
                    get: { seasonsEnabled },
                    set: { enabled in
                        seasonsEnabled = enabled
                        Task {
                            if enabled && model.notifications.permission == .notDetermined {
                                _ = await model.notifications.requestPermission()
                            }
                            if model.notifications.permission == .granted, let client = model.client {
                                await model.notifications.refreshUpcomingSchedule(using: client)
                            }
                        }
                    }
                ))
                .tint(model.settings.resolvedAccentColor)

                Picker("Shows to Follow", selection: $notifyScope) {
                    Text("Everything in My Library").tag("library")
                    Text("Only Shows I've Started").tag("started")
                }
                .disabled(!showsNotificationsOn)

                Picker("Notification Pace", selection: $notifyPacing) {
                    Text("Quiet").tag("quiet")
                    Text("Balanced").tag("balanced")
                    Text("All").tag("all")
                }
                .disabled(!showsNotificationsOn)
            } header: {
                Text("Shows")
            } footer: {
                Text("Balanced: up to 1/day, 5/week · Quiet: up to 3/week. Episodes with a listed air date are announced on time even when Polarity is closed.")
            }

            Section {
                Toggle("Download Finished & Failed Alerts", isOn: Binding(
                    get: { model.notifications.downloadsEnabled },
                    set: { enabled in
                        model.notifications.downloadsEnabled = enabled
                        if enabled && model.notifications.permission == .notDetermined {
                            Task { await requestAndRefresh() }
                        }
                    }
                ))
                .tint(model.settings.resolvedAccentColor)
            } header: {
                Text("Downloads")
            }

            Section {
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Pending Reminders")
                        Spacer()
                        Text("\(model.notifications.scheduledCount) / 60")
                            .foregroundStyle(.secondary)
                            .monospacedDigit()
                    }
                    ProgressView(value: Double(min(model.notifications.scheduledCount, 60)), total: 60)
                        .tint(model.settings.resolvedAccentColor)
                }
                .padding(.vertical, 2)

                Button {
                    Task { await refreshSchedule() }
                } label: {
                    HStack {
                        Label("Refresh Episode Schedule", systemImage: "arrow.clockwise")
                        Spacer()
                        if refreshing { ProgressView() }
                    }
                }
                .disabled(refreshing || model.notifications.permission != .granted || !showsNotificationsOn)

                if model.notifications.scheduledCount > 0 {
                    Button(role: .destructive) {
                        confirmingClear = true
                    } label: {
                        Label("Clear Scheduled Reminders", systemImage: "trash")
                    }
                }
            } header: {
                Text("Schedule")
            } footer: {
                Text("iOS allows up to 60 scheduled episode reminders at once from your Watchlist and Continue Watching shows.")
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .navigationTitle("Notifications")
        .confirmationDialog("Clear Scheduled Reminders?", isPresented: $confirmingClear, titleVisibility: .visible) {
            Button("Clear All (\(model.notifications.scheduledCount))", role: .destructive) {
                model.notifications.clearPending()
                statusNotice = "Cleared scheduled episode reminders."
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Removes all pending local episode alerts until you refresh the schedule again.")
        }
        .task {
            await model.notifications.refreshStatus()
        }
        .onChange(of: notifyScope) { _, _ in
            rescheduleIfPermitted()
        }
        .onChange(of: notifyPacing) { _, _ in
            rescheduleIfPermitted()
        }
        .onChange(of: scenePhase) { _, phase in
            guard phase == .active else { return }
            Task {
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
        case .granted: .green
        case .denied: .orange
        case .notDetermined: .secondary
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
            statusNotice = "Notifications enabled."
        }
    }

    private func refreshSchedule() async {
        guard let client = model.client else { return }
        refreshing = true
        statusNotice = nil
        await model.notifications.refreshUpcomingSchedule(using: client)
        statusNotice = "Scheduled \(model.notifications.scheduledCount) upcoming reminder\(model.notifications.scheduledCount == 1 ? "" : "s")."
        refreshing = false
    }
}
