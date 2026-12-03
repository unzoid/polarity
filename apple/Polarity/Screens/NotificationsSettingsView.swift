import PolarKit
import SwiftUI

/// Native iOS `UNUserNotificationCenter` settings for upcoming episode reminders (up to 60
/// pending) and offline download completion alerts.
struct NotificationsSettingsView: View {
    @Bindable var model: AppModel
    @State private var refreshing = false

    var body: some View {
        List {
            Section {
                LabeledContent("System Permission", value: model.notifications.permission.rawValue)

                if model.notifications.permission == .notDetermined {
                    Button("Allow Notifications") {
                        Task {
                            let granted = await model.notifications.requestPermission()
                            if granted == .granted, let client = model.client {
                                await model.notifications.refreshUpcomingSchedule(using: client)
                            }
                        }
                    }
                    .fontWeight(.semibold)
                } else if model.notifications.permission == .denied {
                    Text("Notifications are turned off in iOS Settings → Polarity.")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                }
            } header: {
                Text("Permission")
            }

            Section {
                Toggle("Upcoming Episode Reminders", isOn: Binding(
                    get: { model.notifications.episodesEnabled },
                    set: { enabled in
                        model.notifications.episodesEnabled = enabled
                        Task {
                            if let client = model.client {
                                await model.notifications.refreshUpcomingSchedule(using: client)
                            }
                        }
                    }
                ))
                Toggle("Download Finished & Failed Alerts", isOn: Binding(
                    get: { model.notifications.downloadsEnabled },
                    set: { model.notifications.downloadsEnabled = $0 }
                ))
            } header: {
                Text("Alert Types")
            } footer: {
                Text("iOS supports up to 60 scheduled episode reminders at once from your Watchlist and Continue Watching shows.")
            }

            Section("Schedule") {
                LabeledContent("Pending Reminders", value: "\(model.notifications.scheduledCount) / 60")

                Button {
                    Task { await refreshSchedule() }
                } label: {
                    HStack {
                        Text("Refresh Episode Schedule")
                        Spacer()
                        if refreshing { ProgressView() }
                    }
                }
                .disabled(refreshing || model.notifications.permission != .granted)

                if model.notifications.scheduledCount > 0 {
                    Button("Clear Scheduled Reminders", role: .destructive) {
                        model.notifications.clearPending()
                    }
                }
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Notifications")
        .task {
            await model.notifications.refreshStatus()
        }
    }

    private func refreshSchedule() async {
        guard let client = model.client else { return }
        refreshing = true
        await model.notifications.refreshUpcomingSchedule(using: client)
        refreshing = false
    }
}
