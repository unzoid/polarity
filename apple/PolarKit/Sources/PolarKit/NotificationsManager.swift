import Foundation
import Observation
import PolarFFI
import UserNotifications

/// Native iOS/iPadOS `UNUserNotificationCenter` manager for upcoming episode reminders (capped
/// at 60 pending items to respect iOS's 64-item limit), immediate download completion alerts, and
/// Rust-validated notification tap routing.
@Observable
@MainActor
public final class NotificationsManager {
    public enum PermissionState: String, Sendable {
        case notDetermined = "Not Asked"
        case granted = "Enabled"
        case denied = "Denied"
    }

    public private(set) var permission: PermissionState = .notDetermined
    public private(set) var scheduledCount: Int = 0
    public var episodesEnabled: Bool {
        didSet { defaults.set(episodesEnabled, forKey: episodesKey) }
    }
    public var downloadsEnabled: Bool {
        didSet { defaults.set(downloadsEnabled, forKey: downloadsKey) }
    }

    public var onRouteTap: ((NotificationRouteInfo) -> Void)?

    private let defaults: UserDefaults
    private let episodesKey = "polarity.notifications.episodes.v1"
    private let downloadsKey = "polarity.notifications.downloads.v1"
    private let delegateProxy = NotificationCenterProxy()

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.episodesEnabled = defaults.object(forKey: episodesKey) as? Bool ?? true
        self.downloadsEnabled = defaults.object(forKey: downloadsKey) as? Bool ?? true
        delegateProxy.onPayload = { [weak self] payload in
            Task { @MainActor in
                self?.handleTapPayload(payload)
            }
        }
        UNUserNotificationCenter.current().delegate = delegateProxy
        Task {
            await refreshStatus()
        }
    }

    public func refreshStatus() async {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        permission = mapStatus(settings.authorizationStatus)
        let pending = await UNUserNotificationCenter.current().pendingNotificationRequests()
        scheduledCount = pending.count
    }

    @discardableResult
    public func requestPermission() async -> PermissionState {
        do {
            let granted = try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])
            permission = granted ? .granted : .denied
        } catch {
            permission = .denied
        }
        return permission
    }

    /// Replaces all pending episode notifications with up to 60 upcoming airings from Rust.
    public func refreshUpcomingSchedule(using client: PolarClient) async {
        let center = UNUserNotificationCenter.current()
        center.removeAllPendingNotificationRequests()
        guard episodesEnabled else {
            scheduledCount = 0
            return
        }
        await refreshStatus()
        guard permission == .granted else {
            scheduledCount = 0
            return
        }
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
        let planned = await client.planEpisodeNotifications(nowMs: nowMs)
        var added = 0
        for item in planned.prefix(60) {
            let delay = Double(item.fireAtMs - nowMs) / 1000.0
            guard delay >= 5 else { continue }
            let content = UNMutableNotificationContent()
            content.title = item.title
            content.body = item.body
            content.sound = .default
            content.userInfo = ["payload": item.payload]
            let trigger = UNTimeIntervalNotificationTrigger(timeInterval: delay, repeats: false)
            let req = UNNotificationRequest(identifier: item.id, content: content, trigger: trigger)
            try? await center.add(req)
            added += 1
        }
        scheduledCount = added
    }

    /// Posts an immediate local notification when an offline download finishes or fails.
    public func postDownloadAlert(videoId: String, using client: PolarClient) async {
        guard downloadsEnabled else { return }
        await refreshStatus()
        guard permission == .granted else { return }
        guard let note = client.downloadNotification(videoId: videoId) else { return }
        let content = UNMutableNotificationContent()
        content.title = note.title
        content.body = note.body
        content.sound = .default
        content.userInfo = ["payload": note.payload]
        let req = UNNotificationRequest(identifier: note.id, content: content, trigger: nil)
        try? await UNUserNotificationCenter.current().add(req)
    }

    public func clearPending() {
        UNUserNotificationCenter.current().removeAllPendingNotificationRequests()
        scheduledCount = 0
    }

    /// Validates a notification payload through Rust before dispatching navigation.
    public func handleTapPayload(_ payload: String) {
        guard let route = validateNotificationRoute(payload: payload) else { return }
        onRouteTap?(route)
    }

    private func mapStatus(_ status: UNAuthorizationStatus) -> PermissionState {
        switch status {
        case .notDetermined: .notDetermined
        case .denied: .denied
        default: .granted
        }
    }
}

private final class NotificationCenterProxy: NSObject, UNUserNotificationCenterDelegate, @unchecked Sendable {
    var onPayload: ((String) -> Void)?

    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse
    ) async {
        if response.actionIdentifier == UNNotificationDefaultActionIdentifier,
           let payload = response.notification.request.content.userInfo["payload"] as? String {
            onPayload?(payload)
        }
    }
}
