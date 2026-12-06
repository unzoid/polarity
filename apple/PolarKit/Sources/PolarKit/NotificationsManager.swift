import Foundation
import Observation
import PolarFFI
#if os(iOS)
import UserNotifications
#endif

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
    public private(set) var readIDs: Set<String> = []
    public var episodesEnabled: Bool {
        didSet { defaults.set(episodesEnabled, forKey: episodesKey) }
    }
    public var downloadsEnabled: Bool {
        didSet { defaults.set(downloadsEnabled, forKey: downloadsKey) }
    }

    public var onRouteTap: ((NotificationRouteInfo) -> Void)?

    private let defaults: UserDefaults
    private let episodesKey = "polarity.notifications.episodes.v1"
    private let seasonsKey = "polarity.notifications.seasons.v1"
    private let scopeKey = "polarity.notifications.scope.v1"
    private let pacingKey = "polarity.notifications.pacing.v1"
    private let downloadsKey = "polarity.notifications.downloads.v1"
    private let readIDsKey = "polarity.notifications.readIDs.v1"
    #if os(iOS)
    private let delegateProxy = NotificationCenterProxy()
    #endif
    private var scheduleGeneration: UInt64 = 0

    /// Reads the live season-premiere preference written by `NotificationsSettingsView` (`polarity.notifications.seasons.v1`).
    public var seasonsEnabled: Bool {
        get { defaults.object(forKey: seasonsKey) as? Bool ?? true }
        set { defaults.set(newValue, forKey: seasonsKey) }
    }

    /// `"library"` (all saved + started shows) or `"started"` (only started/watched shows).
    public var scope: String {
        get { defaults.string(forKey: scopeKey) ?? "library" }
        set { defaults.set(newValue, forKey: scopeKey) }
    }

    /// `"quiet"` (<=3/week), `"balanced"` (<=1/day, <=5/week), or `"all"`.
    public var pacing: String {
        get { defaults.string(forKey: pacingKey) ?? "balanced" }
        set { defaults.set(newValue, forKey: pacingKey) }
    }

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.episodesEnabled = defaults.object(forKey: episodesKey) as? Bool ?? true
        self.downloadsEnabled = defaults.object(forKey: downloadsKey) as? Bool ?? true
        self.readIDs = Set(defaults.stringArray(forKey: readIDsKey) ?? [])
        #if os(iOS)
        delegateProxy.onPayload = { [weak self] payload in
            Task { @MainActor in
                self?.handleTapPayload(payload)
            }
        }
        UNUserNotificationCenter.current().delegate = delegateProxy
        Task {
            await refreshStatus()
        }
        #endif
    }

    public func isRead(_ id: String) -> Bool {
        readIDs.contains(id)
    }

    public func markRead(_ id: String) {
        guard readIDs.insert(id).inserted else { return }
        persistReadIDs()
    }

    public func markAllRead(_ ids: [String]) {
        let before = readIDs.count
        for id in ids { readIDs.insert(id) }
        if readIDs.count != before {
            persistReadIDs()
        }
    }

    private func persistReadIDs() {
        // Cap persisted read IDs so UserDefaults stays compact over long usage.
        if readIDs.count > 400 {
            readIDs = Set(readIDs.sorted().suffix(250))
        }
        defaults.set(Array(readIDs), forKey: readIDsKey)
    }

    public func refreshStatus() async {
        #if os(iOS)
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        permission = mapStatus(settings.authorizationStatus)
        let pending = await UNUserNotificationCenter.current().pendingNotificationRequests()
        scheduledCount = pending.count
        #else
        permission = .denied
        scheduledCount = 0
        #endif
    }

    @discardableResult
    public func requestPermission() async -> PermissionState {
        #if os(iOS)
        do {
            let granted = try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])
            permission = granted ? .granted : .denied
        } catch {
            permission = .denied
        }
        return permission
        #else
        permission = .denied
        return permission
        #endif
    }

    /// Pure deterministic filter applying episode/season toggles, scope (`library` vs `started`),
    /// and pacing (`quiet`: <=3/wk, `balanced`: <=1/day & <=5/wk, `all`) before scheduling.
    public static func filterPlanned(
        _ planned: [PlannedNotificationInfo],
        episodesEnabled: Bool,
        seasonsEnabled: Bool,
        scope: String,
        startedShowIDs: Set<String>,
        pacing: String
    ) -> [PlannedNotificationInfo] {
        guard episodesEnabled || seasonsEnabled else { return [] }

        let chronological = planned.sorted { $0.fireAtMs < $1.fireAtMs }
        var dayCounts: [Int64: Int] = [:]
        var weekCounts: [Int64: Int] = [:]
        var selected: [PlannedNotificationInfo] = []

        for item in chronological {
            let premiere = isSeasonPremiere(item)
            if !episodesEnabled && !premiere {
                continue
            }
            if !seasonsEnabled && isReturningSeasonPremiere(item) {
                continue
            }

            if scope == "started" {
                if case let .detail(_, showId) = validateNotificationRoute(payload: item.payload) {
                    if !startedShowIDs.contains(showId) {
                        continue
                    }
                }
            }

            let day = item.fireAtMs / 86_400_000
            let week = day / 7
            switch pacing {
            case "quiet":
                if (weekCounts[week] ?? 0) >= 3 { continue }
            case "balanced":
                if (dayCounts[day] ?? 0) >= 1 || (weekCounts[week] ?? 0) >= 5 { continue }
            default:
                break
            }

            dayCounts[day, default: 0] += 1
            weekCounts[week, default: 0] += 1
            selected.append(item)
            if selected.count >= 60 {
                break
            }
        }
        return selected
    }

    private static func seasonAndEpisode(from item: PlannedNotificationInfo) -> (season: Int, episode: Int)? {
        // Rust formats episode notification IDs as `ep:<showId>:<season>:<episode>`.
        let raw = item.id.hasPrefix("ep:") ? String(item.id.dropFirst(3)) : item.id
        let parts = raw.split(separator: ":")
        guard parts.count >= 3,
              let season = Int(parts[parts.count - 2]),
              let episode = Int(parts[parts.count - 1]) else {
            return nil
        }
        return (season, episode)
    }

    private static func isSeasonPremiere(_ item: PlannedNotificationInfo) -> Bool {
        if let se = seasonAndEpisode(from: item) {
            return se.season >= 1 && se.episode == 1
        }
        return item.body.contains(" E1 ") || item.body.hasSuffix(" E1 is out")
    }

    private static func isReturningSeasonPremiere(_ item: PlannedNotificationInfo) -> Bool {
        if let se = seasonAndEpisode(from: item) {
            return se.season > 1 && se.episode == 1
        }
        return false
    }

    /// Replaces all pending episode notifications with up to 60 upcoming airings from Rust,
    /// honoring `episodesEnabled`, `seasonsEnabled`, `scope`, and `pacing`.
    public func refreshUpcomingSchedule(using client: PolarClient) async {
        #if os(iOS)
        scheduleGeneration &+= 1
        let generation = scheduleGeneration
        let center = UNUserNotificationCenter.current()
        let existing = await center.pendingNotificationRequests()
        let episodeIds = existing.map(\.identifier).filter { $0.hasPrefix("ep:") }
        if !episodeIds.isEmpty {
            center.removePendingNotificationRequests(withIdentifiers: episodeIds)
        }
        guard generation == scheduleGeneration else { return }
        let wantEpisodes = episodesEnabled
        let wantSeasons = seasonsEnabled
        guard wantEpisodes || wantSeasons else {
            scheduledCount = 0
            return
        }
        await refreshStatus()
        guard generation == scheduleGeneration else { return }
        guard permission == .granted else {
            scheduledCount = 0
            return
        }
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
        let planned = await client.planEpisodeNotifications(nowMs: nowMs)
        guard generation == scheduleGeneration else { return }

        let currentScope = scope
        let startedIDs: Set<String>
        if currentScope == "started" {
            let cw = client.continueWatching().map(\.metaId)
            let hist = client.watchHistory().map(\.metaId)
            startedIDs = Set(cw + hist)
        } else {
            startedIDs = []
        }

        let filtered = Self.filterPlanned(
            planned,
            episodesEnabled: wantEpisodes,
            seasonsEnabled: wantSeasons,
            scope: currentScope,
            startedShowIDs: startedIDs,
            pacing: pacing
        )

        var added = 0
        for item in filtered {
            guard generation == scheduleGeneration else { return }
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
        if generation == scheduleGeneration {
            scheduledCount = added
        }
        #else
        _ = client
        scheduledCount = 0
        #endif
    }

    /// Posts an immediate local notification when an offline download finishes or fails.
    public func postDownloadAlert(videoId: String, using client: PolarClient) async {
        #if os(iOS)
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
        #else
        _ = (videoId, client)
        #endif
    }

    public func clearPending() {
        scheduleGeneration &+= 1
        #if os(iOS)
        UNUserNotificationCenter.current().removeAllPendingNotificationRequests()
        #endif
        scheduledCount = 0
    }

    /// Validates a notification payload through Rust before dispatching navigation.
    public func handleTapPayload(_ payload: String) {
        guard let route = validateNotificationRoute(payload: payload) else { return }
        onRouteTap?(route)
    }

    #if os(iOS)
    private func mapStatus(_ status: UNAuthorizationStatus) -> PermissionState {
        switch status {
        case .notDetermined: .notDetermined
        case .denied: .denied
        default: .granted
        }
    }
    #endif
}

#if os(iOS)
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
#endif
