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

        public var localizedLabel: String {
            switch self {
            case .notDetermined:
                PolarL10n.string("apple_settings.notificationsPermissionNotAsked", defaultValue: "Not Asked")
            case .granted:
                PolarL10n.string("apple_settings.notificationsPermissionEnabled", defaultValue: "Enabled")
            case .denied:
                PolarL10n.string("apple_settings.notificationsPermissionDenied", defaultValue: "Denied")
            }
        }
    }

    public private(set) var permission: PermissionState = .notDetermined
    public private(set) var scheduledCount: Int = 0
    public private(set) var activeSpace: String = "local"
    public private(set) var readIDs: Set<String> = []
    public var episodesEnabled: Bool {
        didSet { defaults.set(episodesEnabled, forKey: episodesKey) }
    }
    public var downloadsEnabled: Bool {
        didSet { defaults.set(downloadsEnabled, forKey: downloadsKey) }
    }
    /// Live season-premiere preference (`polarity.notifications.seasons.v1`).
    public var seasonsEnabled: Bool {
        didSet { defaults.set(seasonsEnabled, forKey: seasonsKey) }
    }
    /// `"library"` (all saved + started shows) or `"started"` (only started/watched shows).
    public var scope: String {
        didSet { defaults.set(scope, forKey: scopeKey) }
    }
    /// `"quiet"` (<=3/week), `"balanced"` (<=1/day, <=5/week), or `"all"`.
    public var pacing: String {
        didSet { defaults.set(pacing, forKey: pacingKey) }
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

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.episodesEnabled = defaults.object(forKey: episodesKey) as? Bool ?? true
        self.downloadsEnabled = defaults.object(forKey: downloadsKey) as? Bool ?? true
        self.seasonsEnabled = defaults.object(forKey: seasonsKey) as? Bool ?? true
        self.scope = defaults.string(forKey: scopeKey) ?? "library"
        self.pacing = defaults.string(forKey: pacingKey) ?? "balanced"
        loadReadIDs(for: "local")
        #if os(iOS)
        delegateProxy.onResponse = { [weak self] payload, requestIdentifier, readID in
            Task { @MainActor in
                self?.handleTapPayload(payload, requestIdentifier: requestIdentifier, readID: readID)
            }
        }
        UNUserNotificationCenter.current().delegate = delegateProxy
        Task {
            await refreshStatus()
        }
        #endif
    }

    private func scopedReadIDsKey(for space: String) -> String {
        "\(readIDsKey).\(space)"
    }

    private func loadReadIDs(for space: String) {
        let scopedKey = scopedReadIDsKey(for: space)
        if let scoped = defaults.stringArray(forKey: scopedKey) {
            let next = Set(scoped)
            if readIDs != next { readIDs = next }
            return
        }
        if space == "local", let legacy = defaults.stringArray(forKey: readIDsKey) {
            defaults.set(legacy, forKey: scopedKey)
            defaults.removeObject(forKey: readIDsKey)
            let next = Set(legacy)
            if readIDs != next { readIDs = next }
            return
        }
        if !readIDs.isEmpty { readIDs = [] }
    }

    /// Switches the active profile/account space used to scope persisted `readIDs`.
    public func setActiveSpace(_ space: String) {
        let normalized = space.trimmingCharacters(in: .whitespacesAndNewlines)
        let target = normalized.isEmpty ? "local" : normalized
        guard target != activeSpace else { return }
        activeSpace = target
        loadReadIDs(for: target)
    }

    /// Clears persisted read-notification IDs for a deleted or signed-out profile space.
    public func clearReadIDs(for space: String) {
        let normalized = space.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !normalized.isEmpty else { return }
        defaults.removeObject(forKey: scopedReadIDsKey(for: normalized))
        if normalized == "local" {
            defaults.removeObject(forKey: readIDsKey)
        }
        if activeSpace == normalized, !readIDs.isEmpty {
            readIDs = []
        }
    }

    /// Pulls any external `@AppStorage` edits to `polarity.notifications.*` into `@Observable` state.
    public func syncPreferencesFromDefaults() {
        let nextEpisodes = defaults.object(forKey: episodesKey) as? Bool ?? true
        let nextDownloads = defaults.object(forKey: downloadsKey) as? Bool ?? true
        let nextSeasons = defaults.object(forKey: seasonsKey) as? Bool ?? true
        let nextScope = defaults.string(forKey: scopeKey) ?? "library"
        let nextPacing = defaults.string(forKey: pacingKey) ?? "balanced"
        if episodesEnabled != nextEpisodes { episodesEnabled = nextEpisodes }
        if downloadsEnabled != nextDownloads { downloadsEnabled = nextDownloads }
        if seasonsEnabled != nextSeasons { seasonsEnabled = nextSeasons }
        if scope != nextScope { scope = nextScope }
        if pacing != nextPacing { pacing = nextPacing }
    }

    public func isRead(_ id: String) -> Bool {
        readIDs.contains(id)
    }

    public func markRead(_ id: String) {
        guard readIDs.insert(id).inserted else { return }
        persistReadIDs()
    }

    public func markUnread(_ id: String) {
        guard readIDs.remove(id) != nil else { return }
        persistReadIDs()
    }

    public static func episodeNotificationID(videoId: String) -> String {
        "ep:\(videoId)"
    }

    public static func downloadNotificationID(id: String, state: OfflineDownloadState) -> String {
        "dl:\(id):\(state)"
    }

    /// Filters recent aired calendar entries according to the user's episode/season toggles and scope
    /// (`"library"` vs `"started"`), matching `NotificationsSheetView` and Home's unread badge.
    public func filterRecentEpisodes(
        _ entries: [CalendarEntryInfo],
        startedShowIDs: Set<String>,
        windowDays: Int32 = 7
    ) -> [CalendarEntryInfo] {
        guard episodesEnabled || seasonsEnabled else { return [] }
        let windowed = entries
            .filter { $0.dayOffset <= 0 && $0.dayOffset >= -windowDays }
            .sorted { $0.dayOffset > $1.dayOffset }

        let returningSeasonKeys: Set<String> = Set(
            windowed.compactMap { entry in
                entry.season > 1 && entry.episode == 1 ? "\(entry.showId):\(entry.season)" : nil
            }
        )

        return windowed.filter { entry in
            let isPremiere = entry.season >= 1 && entry.episode == 1
            if !episodesEnabled && !isPremiere {
                return false
            }
            if !seasonsEnabled {
                if entry.season > 1 && entry.episode == 1 {
                    return false
                }
                if returningSeasonKeys.contains("\(entry.showId):\(entry.season)") {
                    return false
                }
            }
            if scope == "started" && !startedShowIDs.contains(entry.showId) {
                return false
            }
            return true
        }
    }

    /// Returns recent completed/failed offline download alerts when `downloadsEnabled` is on.
    public func filteredDownloadAlerts(
        from downloads: [OfflineDownload],
        limit: Int = 5
    ) -> [OfflineDownload] {
        guard downloadsEnabled else { return [] }
        return Array(
            downloads
                .filter { $0.state == .done || $0.state == .failed }
                .sorted { $0.addedAt > $1.addedAt }
                .prefix(limit)
        )
    }

    /// Computes total unread notifications across recent aired episodes and download alerts.
    public func unreadCount(
        episodes: [CalendarEntryInfo],
        downloads: [OfflineDownload],
        startedShowIDs: Set<String>
    ) -> Int {
        let epUnread = filterRecentEpisodes(episodes, startedShowIDs: startedShowIDs)
            .filter { !isRead(Self.episodeNotificationID(videoId: $0.videoId)) }
            .count
        let dlUnread = filteredDownloadAlerts(from: downloads)
            .filter { !isRead(Self.downloadNotificationID(id: $0.id, state: $0.state)) }
            .count
        return epUnread + dlUnread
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
        defaults.set(Array(readIDs), forKey: scopedReadIDsKey(for: activeSpace))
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
        // Track returning seasons whose premiere (season > 1, ep 1) appears in this batch so
        // disabling `seasonsEnabled` suppresses that returning season consistently (not just E1
        // while letting E2+ slip through).
        let returningSeasons: Set<String> = Set(
            chronological.compactMap { item in
                guard let info = showAndSeasonEpisode(from: item), info.season > 1, info.episode == 1 else {
                    return nil
                }
                return "\(info.showId):\(info.season)"
            }
        )
        var dayCounts: [Int64: Int] = [:]
        var weekCounts: [Int64: Int] = [:]
        var selected: [PlannedNotificationInfo] = []

        for item in chronological {
            let premiere = isSeasonPremiere(item)
            if !episodesEnabled && !premiere {
                continue
            }
            if !seasonsEnabled {
                if isReturningSeasonPremiere(item) {
                    continue
                }
                if let info = showAndSeasonEpisode(from: item),
                   returningSeasons.contains("\(info.showId):\(info.season)") {
                    continue
                }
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

    private static func showAndSeasonEpisode(from item: PlannedNotificationInfo) -> (showId: String, season: Int, episode: Int)? {
        // Rust formats episode notification IDs as `ep:<showId>:<season>:<episode>`.
        let raw = item.id.hasPrefix("ep:") ? String(item.id.dropFirst(3)) : item.id
        let parts = raw.split(separator: ":")
        guard parts.count >= 3,
              let season = Int(parts[parts.count - 2]),
              let episode = Int(parts[parts.count - 1]) else {
            return nil
        }
        let showId = parts.dropLast(2).joined(separator: ":")
        return (showId, season, episode)
    }

    private static func seasonAndEpisode(from item: PlannedNotificationInfo) -> (season: Int, episode: Int)? {
        guard let info = showAndSeasonEpisode(from: item) else { return nil }
        return (info.season, info.episode)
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

    /// Formats a localized compact episode code (`S1 E2` or `Special 3`) for local notifications.
    public static func localizedEpisodeCode(season: Int, episode: Int) -> String {
        if season == 0 {
            return PolarL10n.format(
                "apple_settings.notificationSpecialCode",
                defaultValue: "Special %1$lld",
                Int64(episode)
            )
        }
        return PolarL10n.format(
            "apple_settings.notificationEpisodeCode",
            defaultValue: "S%1$lld E%2$lld",
            Int64(season),
            Int64(episode)
        )
    }

    /// Builds a localized title and body for a planned upcoming episode notification from its
    /// structured `id` (`ep:<showId>:<season>:<episode>`), `title` (show name), and optional episode title.
    public static func localizedEpisodeNotification(for item: PlannedNotificationInfo) -> (title: String, body: String) {
        guard let se = seasonAndEpisode(from: item) else {
            return (item.title, item.body)
        }
        let code = localizedEpisodeCode(season: se.season, episode: se.episode)
        if let episodeTitle = extractEpisodeTitle(from: item.body) {
            let body = PolarL10n.format(
                "apple_settings.notificationEpisodeOutWithTitle",
                defaultValue: "%1$@ · %2$@ is out",
                code,
                episodeTitle
            )
            return (item.title, body)
        }
        let body = PolarL10n.format(
            "apple_settings.notificationEpisodeOut",
            defaultValue: "%1$@ is out",
            code
        )
        return (item.title, body)
    }

    /// Builds a localized title and body for an immediate offline download completion/failure notification.
    public static func localizedDownloadNotification(
        for note: ImmediateNotificationInfo,
        download: OfflineDownload? = nil
    ) -> (title: String, body: String) {
        let localizedTitle: String
        if download?.state == .done
            || (download == nil && note.title.caseInsensitiveCompare("Download finished") == .orderedSame) {
            localizedTitle = PolarL10n.string(
                "apple_settings.notificationDownloadFinished",
                defaultValue: "Download finished"
            )
        } else if download?.state == .failed
            || (download == nil && note.title.caseInsensitiveCompare("Download failed") == .orderedSame) {
            localizedTitle = PolarL10n.string(
                "apple_settings.notificationDownloadFailed",
                defaultValue: "Download failed"
            )
        } else {
            localizedTitle = note.title
        }

        if let download {
            if let season = download.season, let episode = download.episode {
                let code = localizedEpisodeCode(season: Int(season), episode: Int(episode))
                let body = PolarL10n.format(
                    "apple_settings.notificationDownloadEpisodeBody",
                    defaultValue: "%1$@ · %2$@",
                    download.name,
                    code
                )
                return (localizedTitle, body)
            }
            return (localizedTitle, download.name)
        }

        return (localizedTitle, localizedDownloadBodyFallback(from: note.body))
    }

    private static func extractEpisodeTitle(from rawBody: String) -> String? {
        var trimmed = rawBody.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.hasSuffix(" is out") {
            trimmed = String(trimmed.dropLast(" is out".count))
        }
        guard let separatorRange = trimmed.range(of: " · ") else { return nil }
        let candidate = trimmed[separatorRange.upperBound...].trimmingCharacters(in: .whitespacesAndNewlines)
        return candidate.isEmpty ? nil : candidate
    }

    private static func localizedDownloadBodyFallback(from rawBody: String) -> String {
        guard let separatorRange = rawBody.range(of: " · ", options: .backwards) else {
            return rawBody
        }
        let showName = String(rawBody[..<separatorRange.lowerBound])
        let suffix = rawBody[separatorRange.upperBound...].trimmingCharacters(in: .whitespacesAndNewlines)
        if suffix.hasPrefix("Special "),
           let episode = Int(suffix.dropFirst("Special ".count)) {
            let code = localizedEpisodeCode(season: 0, episode: episode)
            return PolarL10n.format(
                "apple_settings.notificationDownloadEpisodeBody",
                defaultValue: "%1$@ · %2$@",
                showName,
                code
            )
        }
        let tokens = suffix.split(separator: " ")
        if tokens.count == 2,
           tokens[0].hasPrefix("S"),
           tokens[1].hasPrefix("E"),
           let season = Int(tokens[0].dropFirst()),
           let episode = Int(tokens[1].dropFirst()) {
            let code = localizedEpisodeCode(season: season, episode: episode)
            return PolarL10n.format(
                "apple_settings.notificationDownloadEpisodeBody",
                defaultValue: "%1$@ · %2$@",
                showName,
                code
            )
        }
        return rawBody
    }

    /// Replaces all pending episode notifications with up to 60 upcoming airings from Rust,
    /// honoring `episodesEnabled`, `seasonsEnabled`, `scope`, and `pacing`.
    public func refreshUpcomingSchedule(
        using client: PolarClient,
        startedShowIDs providedStartedShowIDs: Set<String>? = nil
    ) async {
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
            if let providedStartedShowIDs {
                startedIDs = providedStartedShowIDs
            } else {
                let cw = client.continueWatching().map(\.metaId)
                let hist = client.watchHistory().map(\.metaId)
                startedIDs = Set(cw + hist)
            }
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
            let localized = Self.localizedEpisodeNotification(for: item)
            content.title = localized.title
            content.body = localized.body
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
        _ = (client, providedStartedShowIDs)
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
        let download = client.downloads().first(where: { $0.id == videoId })
        let localized = Self.localizedDownloadNotification(for: note, download: download)
        let content = UNMutableNotificationContent()
        content.title = localized.title
        content.body = localized.body
        content.sound = .default
        var userInfo: [AnyHashable: Any] = ["payload": note.payload]
        if let download {
            userInfo["readId"] = Self.downloadNotificationID(id: download.id, state: download.state)
        }
        content.userInfo = userInfo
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

    /// Validates a notification payload through Rust before dispatching navigation, and marks the
    /// tapped OS notification identifier (and optional in-app alert ID) as read in the active space.
    public func handleTapPayload(
        _ payload: String,
        requestIdentifier: String? = nil,
        readID: String? = nil
    ) {
        if let requestIdentifier, !requestIdentifier.isEmpty {
            markRead(requestIdentifier)
        }
        if let readID, !readID.isEmpty {
            markRead(readID)
        }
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
    var onResponse: ((String, String, String?) -> Void)?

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
            let requestIdentifier = response.notification.request.identifier
            let readID = response.notification.request.content.userInfo["readId"] as? String
            onResponse?(payload, requestIdentifier, readID)
        }
    }
}
#endif
