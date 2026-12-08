import AVFoundation
import Foundation
import Observation
import PolarFFI
import UIKit
import VideoToolbox

/// Top-level tabs of the native iOS & iPadOS app shell.
public enum AppTab: Hashable, Sendable {
    case home
    case discover
    case anime
    case library
    case search
}

/// Destination for "See All" from a Home shelf or genre jump from Search.
public struct CatalogDestination: Hashable, Sendable {
    public let title: String
    public let contentType: String
    public let catalogId: String
    public let genre: String?
    public let seedId: String?

    public init(
        title: String,
        contentType: String,
        catalogId: String,
        genre: String? = nil,
        seedId: String? = nil
    ) {
        self.title = title
        self.contentType = contentType
        self.catalogId = catalogId
        self.genre = genre
        self.seedId = seedId
    }
}

/// Request that opens the native `.sheet` SourcePickerView for a movie or episode.
public struct SourceSheetRequest: Identifiable, Hashable, Sendable {
    public let id: String
    public let card: Card
    public let videoId: String
    public let subtitle: String?
    public let season: UInt32?
    public let episode: UInt32?
    public let episodeTitle: String?
    public let resumeAt: Double
    public let runtimeSec: Double?
    public let episodes: [Episode]
    /// An anime (Settings → Anime's languages apply in the player).
    public let isAnime: Bool
    /// Play the best match as soon as the sources are in (Settings → Sources → Auto-Pick), rather than list them.
    public let autoStart: Bool

    public init(
        card: Card,
        videoId: String,
        subtitle: String? = nil,
        season: UInt32? = nil,
        episode: UInt32? = nil,
        episodeTitle: String? = nil,
        resumeAt: Double = 0,
        runtimeSec: Double? = nil,
        episodes: [Episode] = [],
        isAnime: Bool = false,
        autoStart: Bool = false
    ) {
        self.isAnime = isAnime
        self.autoStart = autoStart
        self.id = "\(card.id)|\(videoId)"
        self.card = card
        self.videoId = videoId
        self.subtitle = subtitle
        self.season = season
        self.episode = episode
        self.episodeTitle = episodeTitle
        self.resumeAt = resumeAt
        self.runtimeSec = runtimeSec
        self.episodes = episodes
    }
}

public extension Card {
    var asSavedTitle: SavedTitle {
        SavedTitle(id: id, kind: kind, name: name, poster: poster, addedAt: 0)
    }
}

public extension SavedTitle {
    var asCard: Card {
        Card(
            id: id,
            kind: kind,
            name: name,
            poster: poster,
            background: nil,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
    }
}

public extension Resume {
    var asCard: Card {
        Card(
            id: metaId,
            kind: kind,
            name: name,
            poster: poster,
            background: background,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
    }

    var progressFraction: Double {
        guard duration > 0 else { return 0 }
        return min(max(position / duration, 0), 1)
    }

    var episodeSubtitle: String? {
        if let season, let episode {
            if let episodeTitle, !episodeTitle.isEmpty {
                return "S\(season)E\(episode) · \(episodeTitle)"
            }
            return "S\(season)E\(episode)"
        }
        return nil
    }
}

public extension AnimeCard {
    var asCard: Card {
        Card(
            id: id,
            kind: kind,
            name: name,
            poster: poster,
            background: background,
            logo: logo,
            releaseInfo: year.map(String.init),
            rating: score.map { String(format: "%.1f", $0) }
        )
    }
}

public extension PlaylistEntry {
    var asCard: Card {
        Card(
            id: id,
            kind: kind,
            name: name ?? id,
            poster: poster,
            background: nil,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
    }
}

public extension OfflineDownload {
    var progressFraction: Double {
        guard let total, total > 0 else { return state == .done ? 1 : 0 }
        return min(max(Double(received) / Double(total), 0), 1)
    }

    var asCard: Card {
        Card(
            id: metaId,
            kind: kind,
            name: name,
            poster: poster,
            background: background,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
    }

    var episodeSubtitle: String? {
        if let season, let episode {
            if let episodeTitle, !episodeTitle.isEmpty {
                return "S\(season)E\(episode) · \(episodeTitle)"
            }
            return "S\(season)E\(episode)"
        }
        return nil
    }

    func asPlaybackRequest(
        resumeAt: Double = 0,
        episodes: [Episode] = [],
        isAnime: Bool = false,
        runtimeSec: Double? = nil
    ) -> PlaybackSessionRequest {
        let fileURL = URL(fileURLWithPath: file).absoluteString
        let source = Source(
            addon: "Offline Download",
            label: quality.isEmpty ? "Offline" : quality,
            text: name,
            url: fileURL,
            headers: [],
            otherEpisode: false,
            streamJson: "{}"
        )
        return PlaybackSessionRequest(
            card: asCard,
            videoId: id,
            subtitle: episodeSubtitle,
            season: season,
            episode: episode,
            episodeTitle: episodeTitle,
            source: source,
            resumeAt: resumeAt,
            episodes: episodes,
            isAnime: isAnime,
            runtimeSec: runtimeSec
        )
    }
}

public extension LocalMediaFile {
    func asPlaybackRequest(resolvedURL: URL, resumeAt: Double = 0) -> PlaybackSessionRequest {
        let card = Card(
            id: "local:\(id)",
            kind: "movie",
            name: name,
            poster: nil,
            background: nil,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
        let source = Source(
            addon: "Local File",
            label: "Local File",
            text: resolvedURL.lastPathComponent,
            url: resolvedURL.absoluteString,
            headers: [],
            otherEpisode: false,
            streamJson: "{}"
        )
        return PlaybackSessionRequest(
            card: card,
            videoId: "local:\(id)",
            subtitle: "Local File",
            source: source,
            resumeAt: resumeAt
        )
    }
}

/// Hydrated display metadata for a `PlaylistEntry` (populated from local library/history first,
/// then lazily enriched via `PolarClient.meta` so synced playlists never stay stuck on raw IDs).
public struct ResolvedPlaylistItemDisplay: Equatable, Sendable {
    public let id: String
    public let kind: String
    public let name: String
    public let poster: String?
    public let isHydrated: Bool

    public init(id: String, kind: String, name: String, poster: String?, isHydrated: Bool) {
        self.id = id
        self.kind = kind
        self.name = name
        self.poster = poster
        self.isHydrated = isHydrated
    }

    public var asCard: Card {
        Card(
            id: id,
            kind: kind,
            name: name,
            poster: poster,
            background: nil,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
    }
}

/// Persisted wrong-PIN attempt state for a single profile.
public struct PinAttemptRecord: Codable, Equatable, Sendable {
    public let fails: Int
    public let untilMs: Int64

    public init(fails: Int, untilMs: Int64) {
        self.fails = max(0, fails)
        self.untilMs = max(0, untilMs)
    }

    public static let none = PinAttemptRecord(fails: 0, untilMs: 0)
}

/// Per-profile exponential PIN lockout persisted in `UserDefaults`:
/// 3 free attempts, then 30s -> 1m -> 5m -> 15m -> 1h (`src/lib/account/pinTries.ts`).
@Observable
@MainActor
public final class PinAttemptLimiter {
    public static let freeTries: Int = 3
    public static let backoffLadderSeconds: [TimeInterval] = [30, 60, 300, 900, 3600]

    public private(set) var records: [String: PinAttemptRecord] = [:]

    private let defaults: UserDefaults
    private let storageKey: String

    public init(defaults: UserDefaults = .standard, storageKey: String = "polarity.pinTries.v1") {
        self.defaults = defaults
        self.storageKey = storageKey
        load()
    }

    public static func waitDuration(afterFails fails: Int) -> TimeInterval {
        guard fails >= freeTries else { return 0 }
        let idx = min(fails - freeTries, backoffLadderSeconds.count - 1)
        return backoffLadderSeconds[idx]
    }

    public func record(for profileId: String) -> PinAttemptRecord {
        records[profileId] ?? .none
    }

    public func remainingLockoutSeconds(for profileId: String, now: Date = Date()) -> TimeInterval {
        let entry = record(for: profileId)
        guard entry.fails >= Self.freeTries, entry.untilMs > 0 else { return 0 }
        let nowMs = Int64(now.timeIntervalSince1970 * 1000)
        let remaining = Double(entry.untilMs - nowMs) / 1000.0
        let maxWait = Self.waitDuration(afterFails: entry.fails)
        return max(0, min(remaining, maxWait))
    }

    public func isLockedOut(for profileId: String, now: Date = Date()) -> Bool {
        remainingLockoutSeconds(for: profileId, now: now) > 0
    }

    public func lockoutMessage(for profileId: String, now: Date = Date()) -> String? {
        let remaining = remainingLockoutSeconds(for: profileId, now: now)
        guard remaining > 0 else { return nil }
        return Self.formatWaitMessage(seconds: remaining)
    }

    public static func formatWaitMessage(seconds: TimeInterval) -> String {
        let totalSeconds = max(1, Int(ceil(seconds)))
        if totalSeconds < 60 {
            return "Try again in \(totalSeconds) \(totalSeconds == 1 ? "second" : "seconds")."
        }
        let minutes = Int(ceil(Double(totalSeconds) / 60.0))
        return "Try again in \(minutes) \(minutes == 1 ? "minute" : "minutes")."
    }

    @discardableResult
    public func recordFailure(for profileId: String, now: Date = Date()) -> PinAttemptRecord {
        let current = record(for: profileId)
        let nextFails = current.fails + 1
        let wait = Self.waitDuration(afterFails: nextFails)
        let untilMs: Int64 = wait > 0
            ? Int64((now.timeIntervalSince1970 + wait) * 1000)
            : 0
        let updated = PinAttemptRecord(fails: nextFails, untilMs: untilMs)
        records[profileId] = updated
        persist()
        return updated
    }

    public func clear(for profileId: String) {
        guard records.removeValue(forKey: profileId) != nil else { return }
        persist()
    }

    public func clearAll() {
        guard !records.isEmpty else { return }
        records = [:]
        defaults.removeObject(forKey: storageKey)
    }

    private func load() {
        guard let data = defaults.data(forKey: storageKey),
              let decoded = try? JSONDecoder().decode([String: PinAttemptRecord].self, from: data) else {
            records = [:]
            return
        }
        records = decoded
    }

    private func persist() {
        if records.isEmpty {
            defaults.removeObject(forKey: storageKey)
        } else if let data = try? JSONEncoder().encode(records) {
            defaults.set(data, forKey: storageKey)
        }
    }
}

private enum AppClientEventKind: Hashable, Sendable {
    case progress
    case downloads
    case library
    case playlists
    case addons
    case settings
    case trackers
    case account
    case party

    init?(_ event: ClientEvent) {
        switch event {
        case .progressChanged: self = .progress
        case .downloadsChanged: self = .downloads
        case .libraryChanged: self = .library
        case .playlistsChanged: self = .playlists
        case .addonsChanged: self = .addons
        case .settingsChanged: self = .settings
        case .trackersChanged: self = .trackers
        case .accountChanged: self = .account
        case .partyChanged: self = .party
        case .probe: return nil
        }
    }
}

private final class AppEventBridge: ClientEventSink, @unchecked Sendable {
    private let lock = NSLock()
    private weak var target: AppModel?
    private var suppressedKinds: [AppClientEventKind: Int] = [:]
    private var pendingKinds: Set<AppClientEventKind> = []
    private var flushScheduled = false

    func attach(_ model: AppModel) {
        lock.lock()
        target = model
        lock.unlock()
    }

    func beginSuppressing(_ kinds: [AppClientEventKind]) {
        lock.lock()
        for kind in kinds {
            suppressedKinds[kind, default: 0] += 1
        }
        lock.unlock()
    }

    func endSuppressing(_ kinds: [AppClientEventKind]) {
        lock.lock()
        for kind in kinds {
            let next = (suppressedKinds[kind] ?? 0) - 1
            if next <= 0 {
                suppressedKinds.removeValue(forKey: kind)
            } else {
                suppressedKinds[kind] = next
            }
        }
        lock.unlock()
    }

    private func drainPending() -> (AppModel?, Set<AppClientEventKind>) {
        lock.lock()
        let model = target
        let kinds = pendingKinds
        pendingKinds.removeAll(keepingCapacity: true)
        flushScheduled = false
        lock.unlock()
        return (model, kinds)
    }

    func onEvent(event: ClientEvent) {
        guard let kind = AppClientEventKind(event) else { return }
        lock.lock()
        if (suppressedKinds[kind] ?? 0) > 0 {
            lock.unlock()
            return
        }
        pendingKinds.insert(kind)
        guard !flushScheduled, target != nil else {
            lock.unlock()
            return
        }
        flushScheduled = true
        lock.unlock()

        Task { @MainActor [weak self] in
            guard let self else { return }
            let (model, kinds) = self.drainPending()
            guard let model, !kinds.isEmpty else { return }
            model.handleClientEvents(kinds)
        }
    }
}

/// Central `@Observable` application state driving the native SwiftUI iOS/iPadOS shell.
/// Keeps all mutations optimistic and delegates domain rules to `PolarClient` (Rust).
@Observable
@MainActor
public final class AppModel {
    public let client: PolarClient?
    public let startError: String?

    public var selectedTab: AppTab = .home
    /// A Library section to open next (Home's Downloads button), taken by the Library when it shows.
    public var pendingLibrarySection: String?
    /// Home's Movies or Shows filter to open on (Settings → Browsing → Start Page), taken by Home when it shows.
    public var pendingHomeFilter: String?
    private var appliedStartPage = false
    public var showingSettings: Bool = false
    public var showingProfileSwitcher: Bool = false
    public var showingSignIn: Bool = false
    public var showingWatchParty: Bool = false
    public var pendingAddonURL: String?
    public var pendingTvCode: String?
    public var pendingPartyCode: String?
    public var pendingFriendCode: String?
    public var pendingOAuthCallbackURL: URL?
    public var pendingSettingsRoute: String?
    public var pendingLocalFilePlayback: LocalMediaFile?
    public var pendingNotificationRoute: NotificationRouteInfo?
    /// Set when a programmatic `.detail` route switches `selectedTab` to `.home` so shell
    /// tab-change observers do not immediately close the newly opened Title Drawer.
    public var suppressNextTabDrawerClose: Bool = false
    public var lastDeepLink: URL?

    public private(set) var indexSource: String = "Cinemeta"
    public private(set) var secretsPlace: SecretsPlace = .file
    public private(set) var shelves: [Shelf] = []
    public private(set) var library: [SavedTitle] = []
    public private(set) var libraryIDs: Set<String> = []
    public private(set) var continueWatching: [Resume] = []
    public private(set) var watchHistory: [Resume] = []
    public private(set) var playlists: [PlaylistRecord] = []
    /// Cached display metadata for playlist entries hydrated from local stores or `client.meta`.
    public private(set) var hydratedPlaylistMeta: [String: ResolvedPlaylistItemDisplay] = [:]
    public private(set) var downloads: [OfflineDownload] = []
    /// Cached `videoId -> Resume` map covering all downloaded shows/movies so SwiftUI rows
    /// never invoke synchronous FFI `progressForVideo` during `body` evaluation.
    public private(set) var downloadProgressByVideo: [String: Resume] = [:]
    public private(set) var downloadsStorage: DownloadsStorageSummary?
    public private(set) var recentNotificationEpisodes: [CalendarEntryInfo] = []
    public let localFiles: LocalFilesManager
    public let watchParty: WatchPartySession
    public let notifications: NotificationsManager
    public let pinLimiter: PinAttemptLimiter
    public private(set) var trackers: [TrackerStatusInfo] = []
    public private(set) var settings: PolarSettingsDocument = PolarSettingsDocument() {
        didSet {
            PolarColors.applyAccent(settings.resolvedAccentHex)
            PolarFont.applyFontPreference(settings.uiFont)
            PolarWatched.threshold = Double(settings.watchedThreshold) / 100
            PolarL10n.shared.apply(settingCode: settings.displayLanguage)
        }
    }
    public private(set) var secretsStatus: ConfiguredSecretsInfo = ConfiguredSecretsInfo(
        hasTmdbKey: false,
        hasMdblistKey: false,
        hasOmdbKey: false,
        hasSeekrKey: false
    )
    public private(set) var addons: [InstalledAddonInfo] = []
    public private(set) var addonCatalogs: [AddonCatalogInfo] = []
    public private(set) var recentSearches: [String] = []

    // Account, multi-profile, and encrypted sync state (owned by Rust `crates/account` + `crates/app`).
    public private(set) var accountStatus: AccountStatusInfo = AccountStatusInfo(
        configured: false,
        signedIn: false,
        email: nil,
        userId: nil,
        profiles: [],
        activeProfileId: nil,
        activeSpace: "local",
        secretsMode: .plain,
        hasUnopenedSecrets: false,
        lastSyncedAtMs: nil,
        settingsProblem: nil
    )
    public private(set) var isSyncing: Bool = false
    public private(set) var lastSyncSummary: AccountSyncResult?
    public var accountError: String?
    public var lastError: String?
    /// Monotonically bumped whenever `recordLastError` sets a user-facing error, so UI observers
    /// can present toasts even when two consecutive operations fail with identical text.
    public private(set) var lastErrorNonce: UInt64 = 0

    private let defaults: UserDefaults
    private let eventBridge: AppEventBridge?
    private let recentKeyPrefix = "polarity.recentSearches.v1"
    private var loadedRecentSearchesSpace: String?
    private var scheduledSyncTask: Task<Void, Never>?
    private var activeSyncTask: Task<Void, Never>?
    private var debouncedSettingsTask: Task<Void, Never>?
    private var pendingDebouncedSettings: (doc: PolarSettingsDocument, secrets: [String: String?])?
    private var syncGeneration: UInt64 = 0
    private var needsResync = false
    private var isSigningOut = false
    private var lastSyncFinishedAt: Date = .distantPast
    private var lastDownloadStates: [String: OfflineDownloadState] = [:]
    private var hydratingPlaylistItemIDs: Set<String> = []
    private var lastNotificationInboxRefreshAt: Date = .distantPast

    public var activeProfile: AccountProfile? {
        guard let id = accountStatus.activeProfileId else { return nil }
        return accountStatus.profiles.first { $0.id == id }
    }

    /// Show IDs started or watched in the active space (used for notification scope filtering).
    public var startedShowIDs: Set<String> {
        Set(continueWatching.map(\.metaId) + watchHistory.map(\.metaId))
    }

    /// Reactive unread notification count for Home's bell badge (episodes + download alerts).
    public var unreadNotificationCount: Int {
        notifications.unreadCount(
            episodes: recentNotificationEpisodes,
            downloads: downloads,
            startedShowIDs: startedShowIDs
        )
    }

    /// Video IDs of offline downloads that meet or exceed `PolarWatched.threshold`.
    public var watchedDownloadVideoIDs: Set<String> {
        Set(downloadProgressByVideo.compactMap { videoId, resume in
            resume.duration > 0 && resume.progressFraction >= PolarWatched.threshold ? videoId : nil
        })
    }

    /// Cached resumable position (seconds) for an offline download, or `0` if unwatched/finished.
    public func cachedDownloadResumePosition(for videoId: String) -> Double {
        guard let entry = downloadProgressByVideo[videoId] else { return 0 }
        guard entry.duration > 0 else { return max(0, entry.position) }
        if entry.progressFraction >= PolarWatched.threshold {
            return 0
        }
        return max(0, entry.position)
    }

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.localFiles = LocalFilesManager(defaults: defaults)
        self.watchParty = WatchPartySession()
        self.notifications = NotificationsManager(defaults: defaults)
        self.pinLimiter = PinAttemptLimiter(defaults: defaults)
        self.recentSearches = []

        do {
            let paths = try PolarClient.defaultPaths()
            let sink = AppEventBridge()
            let createdClient = try PolarClient(paths: paths, secrets: KeychainSecretStore(), events: sink)
            self.eventBridge = sink
            self.client = createdClient
            self.startError = nil
            SmokeDiagnostics.registerSharedClient(createdClient)
            sink.attach(self)
            watchParty.bind(client: createdClient)
            configureAccountFromBundle(createdClient)
            wireNotificationRouting()
            reloadLocalState()
            applyAppearancePreferences()
            if accountStatus.signedIn && accountStatus.configured {
                Task { [weak self] in
                    await self?.syncNow()
                }
            }
        } catch {
            self.eventBridge = nil
            self.client = nil
            self.startError = CoreDiagnostics.redact(error.localizedDescription)
            reloadRecentSearches(for: "local")
            applyAppearancePreferences()
        }
    }

    /// Designated initializer for tests and previews with an explicit `PolarClient`.
    public init(client: PolarClient, defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.eventBridge = nil
        self.localFiles = LocalFilesManager(defaults: defaults)
        self.watchParty = WatchPartySession(client: client)
        self.notifications = NotificationsManager(defaults: defaults)
        self.pinLimiter = PinAttemptLimiter(defaults: defaults)
        self.recentSearches = []
        self.client = client
        self.startError = nil
        wireNotificationRouting()
        reloadLocalState()
        applyAppearancePreferences()
    }

    private func applyAppearancePreferences() {
        PolarColors.applyAccent(settings.resolvedAccentHex)
        PolarFont.applyFontPreference(settings.uiFont)
        PolarWatched.threshold = Double(settings.watchedThreshold) / 100
    }

    private func wireNotificationRouting() {
        notifications.onRouteTap = { [weak self] route in
            guard let self else { return }
            self.applyNotificationRoute(route)
        }
    }

    public func applyNotificationRoute(_ route: NotificationRouteInfo) {
        switch route {
        case .library:
            suppressNextTabDrawerClose = false
            selectedTab = .library
        case .downloads:
            suppressNextTabDrawerClose = false
            pendingLibrarySection = "Downloads"
            selectedTab = .library
        case let .party(code):
            suppressNextTabDrawerClose = false
            pendingPartyCode = normalizePartyCode(input: code)
            showingWatchParty = true
        case .detail:
            if selectedTab != .home {
                suppressNextTabDrawerClose = true
                selectedTab = .home
            }
        }
        pendingNotificationRoute = route
    }

    /// Consumes and returns `suppressNextTabDrawerClose` for shell tab-change coordination.
    @discardableResult
    public func consumeSuppressTabDrawerClose() -> Bool {
        let wasSuppressed = suppressNextTabDrawerClose
        suppressNextTabDrawerClose = false
        return wasSuppressed
    }

    public func clearPendingNotificationRoute() {
        pendingNotificationRoute = nil
    }

    private func configureAccountFromBundle(_ client: PolarClient) {
        let info = Bundle.main.infoDictionary ?? [:]
        let url = (info["PolaritySupabaseURL"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let key = (info["PolaritySupabaseKey"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if !url.isEmpty && !key.isEmpty {
            _ = client.configureAccount(url: url, publishableKey: key)
        }
        client.configureTrackers(
            config: TrackerClientConfig(
                traktClientId: (info["PolarityTraktClientID"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "",
                simklClientId: (info["PolaritySimklClientID"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "",
                anilistClientId: (info["PolarityAniListClientID"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "",
                malClientId: (info["PolarityMALClientID"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            )
        )
    }

    /// Settings → Browsing → Start Page, once at launch (`home`, `movies`, `series`, `anime`, `library`).
    private func applyStartPageOnce() {
        guard !appliedStartPage else { return }
        appliedStartPage = true
        switch settings.startPage {
        case "movies", "series":
            selectedTab = .home
            pendingHomeFilter = settings.startPage
        case "anime":
            selectedTab = .anime
        case "library":
            selectedTab = .library
        case "discover":
            selectedTab = .discover
        default:
            break
        }
    }

    private func recordLastError(_ message: String) {
        lastError = CoreDiagnostics.redact(message)
        lastErrorNonce &+= 1
    }

    private func withBatchedLocalReload<T>(
        suppressing kinds: [AppClientEventKind],
        _ body: () throws -> T
    ) rethrows -> T {
        eventBridge?.beginSuppressing(kinds)
        defer { eventBridge?.endSuppressing(kinds) }
        return try body()
    }

    public func reloadLocalState() {
        guard let client else { return }
        let nextIndexSource = client.indexSource()
        if indexSource != nextIndexSource { indexSource = nextIndexSource }

        let nextSecretsPlace = client.secretsPlace()
        if secretsPlace != nextSecretsPlace { secretsPlace = nextSecretsPlace }

        let nextShelves = client.homeShelves()
        if shelves != nextShelves { shelves = nextShelves }

        let nextLibrary = client.library()
        if library != nextLibrary {
            library = nextLibrary
            libraryIDs = Set(nextLibrary.map(\.id))
        }

        let nextContinue = client.continueWatching()
        if continueWatching != nextContinue { continueWatching = nextContinue }

        let nextHistory = client.watchHistory()
        if watchHistory != nextHistory { watchHistory = nextHistory }

        let nextPlaylists = client.playlists()
        if playlists != nextPlaylists { playlists = nextPlaylists }

        let nextDownloads = client.downloads()
        detectFinishedDownloads(previous: lastDownloadStates, current: nextDownloads, client: client)
        lastDownloadStates = Dictionary(uniqueKeysWithValues: nextDownloads.map { ($0.id, $0.state) })
        if downloads != nextDownloads { downloads = nextDownloads }

        let nextStorage = client.downloadsStorage()
        if downloadsStorage != nextStorage { downloadsStorage = nextStorage }

        rebuildDownloadProgressCache(using: client)

        let nextAddons = client.addons()
        if addons != nextAddons { addons = nextAddons }

        let nextAddonCatalogs = client.addonCatalogs()
        if addonCatalogs != nextAddonCatalogs { addonCatalogs = nextAddonCatalogs }

        let nextAccount = client.accountStatus()
        if accountStatus != nextAccount { accountStatus = nextAccount }
        if loadedRecentSearchesSpace != nextAccount.activeSpace {
            reloadRecentSearches(for: nextAccount.activeSpace)
        }

        let nextTrackers = client.trackersStatus()
        if trackers != nextTrackers { trackers = nextTrackers }

        let nextSecrets = client.secretsStatus()
        if secretsStatus != nextSecrets { secretsStatus = nextSecrets }

        if let json = try? client.settingsJson() {
            let nextSettings = PolarSettingsDocument.from(jsonString: json)
            if settings != nextSettings {
                settings = nextSettings
            }
        }
        applyStartPageOnce()
        watchParty.refreshState()
    }

    private func rebuildDownloadProgressCache(using client: PolarClient) {
        let metaIDs = Set(downloads.map(\.metaId))
        if metaIDs.isEmpty {
            if !downloadProgressByVideo.isEmpty {
                downloadProgressByVideo = [:]
            }
            return
        }
        var nextMap: [String: Resume] = [:]
        for metaId in metaIDs {
            for entry in client.progressFor(metaId: metaId) {
                nextMap[entry.videoId] = entry
            }
        }
        if downloadProgressByVideo != nextMap {
            downloadProgressByVideo = nextMap
        }
    }

    private func reloadProgressSlice() {
        guard let client else { return }
        let nextContinue = client.continueWatching()
        if continueWatching != nextContinue { continueWatching = nextContinue }
        let nextHistory = client.watchHistory()
        if watchHistory != nextHistory { watchHistory = nextHistory }
        rebuildDownloadProgressCache(using: client)
    }

    private func reloadDownloadsSlice() {
        guard let client else { return }
        let nextDownloads = client.downloads()
        detectFinishedDownloads(previous: lastDownloadStates, current: nextDownloads, client: client)
        lastDownloadStates = Dictionary(uniqueKeysWithValues: nextDownloads.map { ($0.id, $0.state) })
        if downloads != nextDownloads { downloads = nextDownloads }
        let nextStorage = client.downloadsStorage()
        if downloadsStorage != nextStorage { downloadsStorage = nextStorage }
        rebuildDownloadProgressCache(using: client)
    }

    private func reloadLibrarySlice() {
        guard let client else { return }
        let nextLibrary = client.library()
        if library != nextLibrary {
            library = nextLibrary
            libraryIDs = Set(nextLibrary.map(\.id))
        }
        let nextShelves = client.homeShelves()
        if shelves != nextShelves { shelves = nextShelves }
    }

    private func reloadPlaylistsSlice() {
        guard let client else { return }
        let nextPlaylists = client.playlists()
        if playlists != nextPlaylists { playlists = nextPlaylists }
    }

    private func reloadAddonsSlice() {
        guard let client else { return }
        let nextAddons = client.addons()
        if addons != nextAddons { addons = nextAddons }
        let nextCatalogs = client.addonCatalogs()
        if addonCatalogs != nextCatalogs { addonCatalogs = nextCatalogs }
        let nextShelves = client.homeShelves()
        if shelves != nextShelves { shelves = nextShelves }
    }

    private func reloadSettingsSlice() {
        guard let client else { return }
        let nextIndex = client.indexSource()
        if indexSource != nextIndex { indexSource = nextIndex }
        let nextSecrets = client.secretsStatus()
        if secretsStatus != nextSecrets { secretsStatus = nextSecrets }
        let nextShelves = client.homeShelves()
        if shelves != nextShelves { shelves = nextShelves }
        if let json = try? client.settingsJson() {
            let nextSettings = PolarSettingsDocument.from(jsonString: json)
            if settings != nextSettings {
                settings = nextSettings
            }
        }
    }

    private func reloadTrackersSlice() {
        guard let client else { return }
        let nextTrackers = client.trackersStatus()
        if trackers != nextTrackers { trackers = nextTrackers }
    }

    /// Refreshes the recent-episodes inbox cache backing `unreadNotificationCount`.
    public func refreshNotificationInbox() async {
        guard let client else { return }
        notifications.syncPreferencesFromDefaults()
        let entries = await client.calendarEpisodes(includeAll: true)
        guard !Task.isCancelled else { return }
        let recent = entries
            .filter { $0.dayOffset <= 0 && $0.dayOffset >= -7 }
            .sorted { $0.dayOffset > $1.dayOffset }
        if recentNotificationEpisodes != recent {
            recentNotificationEpisodes = recent
        }
        lastNotificationInboxRefreshAt = Date()
    }

    /// Foreground lifecycle hook for `.active`: runs throttled account sync, refreshes Watch Party
    /// socket state, and updates notification badge counts when stale.
    public func handleSceneDidBecomeActive() {
        watchParty.handleForeground()
        notifications.syncPreferencesFromDefaults()
        let now = Date()
        if accountStatus.signedIn && accountStatus.configured && accountStatus.activeProfileId != nil {
            if now.timeIntervalSince(lastSyncFinishedAt) >= 30 {
                Task { [weak self] in
                    await self?.syncNow()
                }
            }
        }
        if now.timeIntervalSince(lastNotificationInboxRefreshAt) >= 300 {
            Task { [weak self] in
                await self?.refreshNotificationInbox()
            }
        }
    }

    /// Background lifecycle hook for `.background`: flushes pending debounced settings & Rust store,
    /// triggers immediate sync if one was queued, and marks Watch Party away if not playing audio.
    public func handleSceneDidEnterBackground(isPlayingAudio: Bool = false) {
        flushPendingSettingsWrite()
        try? client?.flush()
        watchParty.handleBackground(isPlayingAudio: isPlayingAudio)
        if scheduledSyncTask != nil {
            scheduledSyncTask?.cancel()
            scheduledSyncTask = nil
            Task { [weak self] in
                await self?.syncNow()
            }
        }
    }

    /// Persists typed Settings back into Rust `polarity.json` (routing API keys to Keychain)
    /// and schedules background account sync when signed in.
    public func saveSettings(
        _ next: PolarSettingsDocument,
        secretOverrides: [String: String?] = [:]
    ) {
        debouncedSettingsTask?.cancel()
        debouncedSettingsTask = nil
        pendingDebouncedSettings = nil
        lastError = nil
        settings = next
        PolarSettingsDocument.syncAnimeNo4kPreference(next.animeNo4k, defaults: defaults)
        persistSettingsNow(next, secretOverrides: secretOverrides)
    }

    /// Updates and persists the profile's interface display language (`""` = System default,
    /// or one of the 25 supported BCP 47 codes), switching runtime localization immediately.
    public func setDisplayLanguage(_ code: String) {
        var next = settings
        next.displayLanguage = code
        PolarL10n.shared.apply(settingCode: code)
        saveSettings(next)
    }

    /// Updates `settings` immediately in memory (e.g. during `ColorPicker` drag frames) while
    /// debouncing Rust JSON disk writes and sync scheduling (~200ms).
    public func saveSettingsDebounced(
        _ next: PolarSettingsDocument,
        secretOverrides: [String: String?] = [:],
        delay: Duration = .milliseconds(200)
    ) {
        lastError = nil
        settings = next
        PolarSettingsDocument.syncAnimeNo4kPreference(next.animeNo4k, defaults: defaults)
        pendingDebouncedSettings = (next, secretOverrides)
        debouncedSettingsTask?.cancel()
        debouncedSettingsTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: delay)
            guard let self, !Task.isCancelled else { return }
            self.flushPendingSettingsWrite()
        }
    }

    /// Immediately writes any pending debounced settings change to disk.
    public func flushPendingSettingsWrite() {
        debouncedSettingsTask?.cancel()
        debouncedSettingsTask = nil
        guard let pending = pendingDebouncedSettings else { return }
        pendingDebouncedSettings = nil
        persistSettingsNow(pending.doc, secretOverrides: pending.secrets)
    }

    private func persistSettingsNow(
        _ next: PolarSettingsDocument,
        secretOverrides: [String: String?] = [:]
    ) {
        guard let client else { return }
        do {
            let existing = (try? client.settingsJson()) ?? "{}"
            let merged = try next.mergedJSON(into: existing, secretOverrides: secretOverrides)
            try withBatchedLocalReload(suppressing: [.settings]) {
                try client.updateSettingsJson(json: merged)
                try? client.flush()
            }
            reloadSettingsSlice()
            scheduleBackgroundSync()
        } catch {
            recordLastError(error.localizedDescription)
        }
    }

    /// Removes a single API key (`tmdbKey`, `mdblistKey`, `omdbKey`, `seekrKey`) from Settings and Keychain.
    public func clearSecretKey(_ key: String) {
        saveSettings(settings, secretOverrides: [key: nil])
    }

    /// Resets all preferences back to Polarity defaults, optionally keeping Keychain API keys.
    public func resetSettings(keepSecrets: Bool = true) {
        debouncedSettingsTask?.cancel()
        debouncedSettingsTask = nil
        pendingDebouncedSettings = nil
        lastError = nil
        guard let client else { return }
        do {
            try withBatchedLocalReload(suppressing: [.settings, .addons]) {
                try client.resetSettings(keepSecrets: keepSecrets)
                try? client.flush()
            }
            reloadLocalState()
            scheduleBackgroundSync()
        } catch {
            recordLastError(error.localizedDescription)
        }
    }

    public func setAddonDisabled(manifestUrl: String, disabled: Bool) {
        lastError = nil
        guard let client else { return }
        do {
            _ = try withBatchedLocalReload(suppressing: [.addons]) {
                try client.addonSetDisabled(manifestUrl: manifestUrl, disabled: disabled)
            }
            reloadAddonsSlice()
            scheduleBackgroundSync()
        } catch {
            recordLastError(error.localizedDescription)
        }
    }

    public func removeAddon(manifestUrl: String) {
        lastError = nil
        guard let client else { return }
        do {
            _ = try withBatchedLocalReload(suppressing: [.addons]) {
                try client.addonRemove(manifestUrl: manifestUrl)
            }
            reloadAddonsSlice()
            scheduleBackgroundSync()
        } catch {
            recordLastError(error.localizedDescription)
        }
    }

    public func moveAddon(from: Int, to: Int) {
        lastError = nil
        guard let client, from >= 0, to >= 0 else { return }
        do {
            _ = try withBatchedLocalReload(suppressing: [.addons]) {
                try client.addonMove(from: UInt32(from), to: UInt32(to))
            }
            reloadAddonsSlice()
            scheduleBackgroundSync()
        } catch {
            recordLastError(error.localizedDescription)
        }
    }

    @discardableResult
    public func refreshAddon(manifestUrl: String) async throws -> InstalledAddonInfo {
        lastError = nil
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let refreshed = try await client.addonRefresh(manifestUrl: manifestUrl)
        reloadAddonsSlice()
        scheduleBackgroundSync()
        return refreshed
    }

    public func cacheSizeBytes() -> UInt64 {
        client?.cacheSizeBytes() ?? 0
    }

    @discardableResult
    public func clearAllCaches() async -> UInt64 {
        await ImagePipeline.shared.clearAllCaches()
        URLCache.shared.removeAllCachedResponses()
        return client?.clearCache() ?? 0
    }

    public func redactedSupportDetails() -> String {
        let raw = client?.redactedDiagnosticsReport() ?? "Polarity core unavailable."
        return CoreDiagnostics.redact(raw)
    }

    private func detectFinishedDownloads(
        previous: [String: OfflineDownloadState],
        current: [OfflineDownload],
        client: PolarClient
    ) {
        for dl in current {
            guard previous[dl.id] == .downloading, dl.state == .done || dl.state == .failed else { continue }
            let id = dl.id
            Task { [weak self] in
                await self?.notifications.postDownloadAlert(videoId: id, using: client)
            }
        }
    }

    public func isSaved(_ id: String) -> Bool {
        libraryIDs.contains(id)
    }

    /// Optimistically toggles a title in the user's library on frame 0, then persists via Rust.
    @discardableResult
    public func toggleLibrary(card: Card) -> Bool {
        lastError = nil
        let wasSaved = libraryIDs.contains(card.id)
        let nextSaved = !wasSaved

        // Optimistic update on frame 0.
        if nextSaved {
            libraryIDs.insert(card.id)
            if !library.contains(where: { $0.id == card.id }) {
                library.insert(card.asSavedTitle, at: 0)
            }
        } else {
            libraryIDs.remove(card.id)
            library.removeAll { $0.id == card.id }
        }

        guard let client else { return nextSaved }
        do {
            let confirmed = try withBatchedLocalReload(suppressing: [.library]) {
                try client.toggleLibrary(item: card.asSavedTitle)
            }
            if confirmed != nextSaved {
                reloadLibrarySlice()
            }
            scheduleBackgroundSync()
            return confirmed
        } catch {
            recordLastError(error.localizedDescription)
            reloadLibrarySlice()
            return wasSaved
        }
    }

    // MARK: - Accounts, Multi-Profile & Sync

    @discardableResult
    public func configureAccount(url: String, publishableKey: String) -> Bool {
        guard let client else { return false }
        let ok = client.configureAccount(url: url, publishableKey: publishableKey)
        reloadLocalState()
        return ok
    }

    public func sendSignInCode(email: String) async throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        accountError = nil
        try await client.accountSendCode(email: email, captchaToken: nil)
    }

    @discardableResult
    public func verifySignInCode(email: String, code: String) async throws -> AccountStatusInfo {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        accountError = nil
        let status = try await client.accountVerifyCode(email: email, code: code)
        syncGeneration &+= 1
        accountStatus = status
        reloadLocalState()
        if status.activeProfileId != nil {
            await syncNow()
        }
        return accountStatus
    }

    public func startTvSignIn() async throws -> TvCodeRequest {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        #if os(tvOS)
        let label = "Apple TV"
        #else
        let label = UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
        #endif
        return try await client.accountTvStart(deviceLabel: label)
    }

    public func claimTvSignIn(poll: String) async throws -> TvClaimStatus {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let claim = try await client.accountTvClaim(poll: poll)
        if case let .approved(status) = claim {
            syncGeneration &+= 1
            accountStatus = status
            reloadLocalState()
            if status.activeProfileId != nil {
                await syncNow()
            }
        }
        return claim
    }

    public func lookUpTvCode(_ code: String) async throws -> String {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        return try await client.accountTvLook(code: code)
    }

    public func answerTvCode(_ code: String, approve: Bool) async throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        try await client.accountTvAnswer(code: code, approve: approve)
    }

    public func refreshProfiles() async {
        guard let client, accountStatus.signedIn else { return }
        accountError = nil
        do {
            _ = try await client.accountRefreshProfiles()
            reloadLocalState()
        } catch {
            accountError = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    @discardableResult
    public func createProfile(name: String, avatar: String?) async throws -> AccountProfile {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let created = try await client.accountCreateProfile(name: name, avatar: avatar)
        reloadLocalState()
        return created
    }

    @discardableResult
    public func updateProfile(id: String, name: String?, avatar: String?) async throws -> AccountProfile {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let updated = try await client.accountUpdateProfile(profileId: id, name: name, avatar: avatar)
        reloadLocalState()
        return updated
    }

    @discardableResult
    public func updateProfileLock(
        id: String,
        pin: ProfilePinUpdate = .keep,
        viewingLimit: UInt8?,
        hideUnrated: Bool
    ) async throws -> AccountProfile {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let updated = try await client.accountUpdateProfileLock(
            profileId: id,
            pin: pin,
            viewingLimit: viewingLimit,
            hideUnrated: hideUnrated
        )
        reloadLocalState()
        return updated
    }

    public func deleteProfile(id: String) async throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let previousActive = accountStatus.activeProfileId
        if previousActive == id {
            flushPendingSettingsWrite()
            watchParty.leaveParty()
            pendingPartyCode = nil
            pendingTvCode = nil
            pendingFriendCode = nil
        }
        accountStatus = try await client.accountDeleteProfile(profileId: id)
        pinLimiter.clear(for: id)
        defaults.removeObject(forKey: recentSearchesKey(for: id))
        if previousActive == id || accountStatus.activeProfileId != previousActive {
            syncGeneration &+= 1
            watchParty.leaveParty()
            hydratedPlaylistMeta = [:]
            recentNotificationEpisodes = []
        }
        reloadLocalState()
    }

    /// Verifies a 4-digit PIN for `profileId` against its PBKDF2-HMAC-SHA256 hash.
    /// Returns `true` when the profile has no PIN lock or the PIN matches.
    public func verifyProfilePin(profileId: String, pin: String) -> Bool {
        guard let client else { return false }
        return client.accountVerifyProfilePin(profileId: profileId, pin: pin)
    }

    /// Verifies a 4-digit PIN for `profileId` off `@MainActor` via Tokio's blocking pool.
    /// Returns `true` when the profile has no PIN lock or the PIN matches.
    public func verifyProfilePinAsync(profileId: String, pin: String) async -> Bool {
        guard let client else { return false }
        return await client.accountVerifyProfilePinAsync(profileId: profileId, pin: pin)
    }

    public func selectProfile(id: String, importLocal: Bool = false, pin: String? = nil) async throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        if let profile = accountStatus.profiles.first(where: { $0.id == id }), profile.hasPin {
            if let lockout = pinLimiter.lockoutMessage(for: id) {
                throw CoreError.Unsupported(message: lockout)
            }
            guard let pin, await client.accountVerifyProfilePinAsync(profileId: id, pin: pin) else {
                pinLimiter.recordFailure(for: id)
                if let lockout = pinLimiter.lockoutMessage(for: id) {
                    throw CoreError.Unsupported(message: "Incorrect profile PIN. \(lockout)")
                }
                throw CoreError.Unsupported(message: "Incorrect profile PIN.")
            }
            pinLimiter.clear(for: id)
        }
        flushPendingSettingsWrite()
        watchParty.leaveParty()
        pendingPartyCode = nil
        pendingTvCode = nil
        pendingFriendCode = nil
        scheduledSyncTask?.cancel()
        scheduledSyncTask = nil
        syncGeneration &+= 1
        needsResync = false
        if let running = activeSyncTask {
            running.cancel()
            await running.value
        }
        accountStatus = try await client.accountSelectProfile(profileId: id, importLocal: importLocal)
        hydratedPlaylistMeta = [:]
        recentNotificationEpisodes = []
        reloadLocalState()
        if accountStatus.configured {
            await syncNow()
        }
    }

    public func syncNow() async {
        guard !isSigningOut,
              client != nil,
              accountStatus.signedIn,
              accountStatus.configured,
              accountStatus.activeProfileId != nil
        else {
            return
        }
        if let existing = activeSyncTask {
            needsResync = true
            await existing.value
            return
        }

        let task = Task { @MainActor [weak self] in
            guard let self else { return }
            self.isSyncing = true
            defer {
                self.isSyncing = false
                self.activeSyncTask = nil
            }
            repeat {
                self.needsResync = false
                guard !self.isSigningOut,
                      let client = self.client,
                      self.accountStatus.signedIn,
                      self.accountStatus.configured,
                      self.accountStatus.activeProfileId != nil
                else {
                    break
                }
                let gen = self.syncGeneration
                self.accountError = nil
                do {
                    let result = try await client.accountSyncNow()
                    guard self.syncGeneration == gen, self.accountStatus.signedIn, !self.isSigningOut else {
                        continue
                    }
                    self.lastSyncSummary = result
                    self.reloadLocalState()
                    self.lastSyncFinishedAt = Date()
                } catch {
                    guard self.syncGeneration == gen, self.accountStatus.signedIn, !self.isSigningOut else {
                        continue
                    }
                    self.accountError = CoreDiagnostics.redact(error.localizedDescription)
                    self.lastSyncFinishedAt = Date()
                }
            } while self.needsResync
        }
        activeSyncTask = task
        await task.value
    }

    public func setPassphrase(_ passphrase: String) async throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        try client.accountSetPassphrase(passphrase: passphrase)
        reloadLocalState()
        await syncNow()
    }

    public func unlockPassphrase(_ passphrase: String) async throws -> AccountSyncResult {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        accountError = nil
        let result = try await client.accountUnlockPassphrase(passphrase: passphrase)
        lastSyncSummary = result
        reloadLocalState()
        return result
    }

    public func removePassphrase() async throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        try client.accountRemovePassphrase()
        reloadLocalState()
        await syncNow()
    }

    public func setupSources() -> [SetupSourceInfo] {
        client?.accountSetupSources() ?? []
    }

    @discardableResult
    public func copySetup(fromSpaceId: String) async throws -> [String] {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let missing = try await client.accountCopySetup(fromSpaceId: fromSpaceId)
        reloadLocalState()
        scheduleBackgroundSync()
        return missing
    }

    public func signOut(flushFirst: Bool = true) async {
        flushPendingSettingsWrite()
        watchParty.leaveParty()
        pendingPartyCode = nil
        pendingTvCode = nil
        pendingFriendCode = nil
        pendingOAuthCallbackURL = nil
        accountError = nil
        scheduledSyncTask?.cancel()
        scheduledSyncTask = nil
        syncGeneration &+= 1
        needsResync = false
        let previousSpace = accountStatus.activeSpace
        let previousProfileIDs = accountStatus.profiles.map(\.id)
        guard let client else { return }
        isSigningOut = true
        defer { isSigningOut = false }
        if let running = activeSyncTask {
            running.cancel()
            await running.value
        }
        do {
            accountStatus = try await client.accountSignOut(flushFirst: flushFirst)
            syncGeneration &+= 1
            needsResync = false
            lastSyncSummary = nil
            accountError = nil
            hydratedPlaylistMeta = [:]
            recentNotificationEpisodes = []
            // Clear profile-scoped recent searches on sign-out so signed-out guest space stays clean.
            if previousSpace != "local" {
                defaults.removeObject(forKey: recentSearchesKey(for: previousSpace))
            }
            for profileId in previousProfileIDs {
                defaults.removeObject(forKey: recentSearchesKey(for: profileId))
            }
            defaults.removeObject(forKey: recentSearchesKey(for: "local"))
            defaults.removeObject(forKey: recentKeyPrefix)
            recentSearches = []
            loadedRecentSearchesSpace = accountStatus.activeSpace
            reloadLocalState()
        } catch {
            accountError = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    /// Debounced background sync after local library/progress/settings/add-on edits.
    public func scheduleBackgroundSync() {
        guard !isSigningOut, accountStatus.signedIn, accountStatus.configured, accountStatus.activeProfileId != nil else { return }
        scheduledSyncTask?.cancel()
        scheduledSyncTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(5))
            guard !Task.isCancelled else { return }
            await self?.syncNow()
        }
    }

    // MARK: - Playlists, Downloads & Watched State

    /// Resolves display name and poster for a playlist entry using embedded metadata, local library/history,
    /// and lazily cached `client.meta` lookups so synced playlists never remain stuck on raw IDs.
    public func resolvedPlaylistDisplay(for entry: PlaylistEntry) -> ResolvedPlaylistItemDisplay {
        let embeddedName = entry.name?.trimmingCharacters(in: .whitespacesAndNewlines)
        let validEmbeddedName = embeddedName.flatMap { !$0.isEmpty && $0 != entry.id ? $0 : nil }
        if let validEmbeddedName, let poster = entry.poster, !poster.isEmpty {
            return ResolvedPlaylistItemDisplay(
                id: entry.id,
                kind: entry.kind,
                name: validEmbeddedName,
                poster: poster,
                isHydrated: true
            )
        }
        if let cached = hydratedPlaylistMeta[entry.id] {
            return cached
        }
        if let saved = library.first(where: { $0.id == entry.id }) {
            let name = saved.name.isEmpty ? (embeddedName ?? entry.id) : saved.name
            return ResolvedPlaylistItemDisplay(
                id: entry.id,
                kind: saved.kind,
                name: name,
                poster: saved.poster ?? entry.poster,
                isHydrated: !saved.name.isEmpty
            )
        }
        if let resumed = continueWatching.first(where: { $0.metaId == entry.id })
            ?? watchHistory.first(where: { $0.metaId == entry.id }) {
            let name = resumed.name.isEmpty ? (embeddedName ?? entry.id) : resumed.name
            return ResolvedPlaylistItemDisplay(
                id: entry.id,
                kind: resumed.kind,
                name: name,
                poster: resumed.poster ?? entry.poster,
                isHydrated: !resumed.name.isEmpty
            )
        }
        return ResolvedPlaylistItemDisplay(
            id: entry.id,
            kind: entry.kind,
            name: validEmbeddedName ?? entry.id,
            poster: entry.poster,
            isHydrated: validEmbeddedName != nil
        )
    }

    /// Lazily fetches metadata via `client.meta` for any playlist items still lacking a title or poster
    /// after checking local library/history, caching resolved displays in `hydratedPlaylistMeta`.
    public func hydratePlaylistItems(_ entries: [PlaylistEntry]) async {
        guard let client else { return }
        var seen: Set<String> = []
        var missing: [PlaylistEntry] = []
        for entry in entries {
            guard seen.insert(entry.id).inserted else { continue }
            guard !hydratingPlaylistItemIDs.contains(entry.id) else { continue }
            let current = resolvedPlaylistDisplay(for: entry)
            if current.isHydrated && current.poster != nil {
                if hydratedPlaylistMeta[entry.id] == nil {
                    hydratedPlaylistMeta[entry.id] = current
                }
                continue
            }
            hydratingPlaylistItemIDs.insert(entry.id)
            missing.append(entry)
        }
        guard !missing.isEmpty else { return }
        defer {
            for entry in missing {
                hydratingPlaylistItemIDs.remove(entry.id)
            }
        }

        let maxConcurrency = 4
        var index = 0
        while index < missing.count, !Task.isCancelled {
            let end = min(index + maxConcurrency, missing.count)
            let batch = Array(missing[index..<end])
            index = end
            let resolvedBatch: [(String, ResolvedPlaylistItemDisplay)] = await withTaskGroup(
                of: (String, ResolvedPlaylistItemDisplay)?.self
            ) { group in
                for entry in batch {
                    group.addTask {
                        guard !Task.isCancelled else { return nil }
                        guard let title = try? await client.meta(kind: entry.kind, id: entry.id) else {
                            return nil
                        }
                        let card = title.card
                        let display = ResolvedPlaylistItemDisplay(
                            id: entry.id,
                            kind: card.kind.isEmpty ? entry.kind : card.kind,
                            name: card.name.isEmpty ? (entry.name ?? entry.id) : card.name,
                            poster: card.poster ?? entry.poster,
                            isHydrated: !card.name.isEmpty
                        )
                        return (entry.id, display)
                    }
                }
                var out: [(String, ResolvedPlaylistItemDisplay)] = []
                for await pair in group {
                    if let pair { out.append(pair) }
                }
                return out
            }
            guard !Task.isCancelled else { return }
            for (id, display) in resolvedBatch {
                hydratedPlaylistMeta[id] = display
            }
        }
    }

    /// Hydrates all unhydrated entries across every playlist in `playlists`.
    public func hydrateAllPlaylists() async {
        let allEntries = playlists.flatMap(\.items)
        await hydratePlaylistItems(allEntries)
    }

    @discardableResult
    public func createPlaylist(name: String, firstCard: Card? = nil) throws -> PlaylistRecord {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let entry = firstCard.map { PlaylistEntry(id: $0.id, kind: $0.kind, name: $0.name, poster: $0.poster) }
        let created = try withBatchedLocalReload(suppressing: [.playlists]) {
            try client.playlistCreate(name: name, first: entry)
        }
        reloadPlaylistsSlice()
        scheduleBackgroundSync()
        return created
    }

    public func renamePlaylist(id: String, name: String) throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        _ = try withBatchedLocalReload(suppressing: [.playlists]) {
            try client.playlistRename(id: id, name: name)
        }
        reloadPlaylistsSlice()
        scheduleBackgroundSync()
    }

    public func deletePlaylist(id: String) throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        _ = try withBatchedLocalReload(suppressing: [.playlists]) {
            try client.playlistDelete(id: id)
        }
        reloadPlaylistsSlice()
        scheduleBackgroundSync()
    }

    public func togglePlaylistMembership(playlistId: String, card: Card) throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let exists = playlists.first(where: { $0.id == playlistId })?.items.contains(where: { $0.id == card.id }) ?? false
        try withBatchedLocalReload(suppressing: [.playlists]) {
            if exists {
                _ = try client.playlistRemoveItem(id: playlistId, itemId: card.id)
            } else {
                _ = try client.playlistAddItem(
                    id: playlistId,
                    item: PlaylistEntry(id: card.id, kind: card.kind, name: card.name, poster: card.poster)
                )
            }
        }
        reloadPlaylistsSlice()
        scheduleBackgroundSync()
    }

    public func movePlaylistItem(playlistId: String, from: Int, to: Int) throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        guard from >= 0, to >= 0 else { return }
        _ = try withBatchedLocalReload(suppressing: [.playlists]) {
            try client.playlistMoveItem(id: playlistId, from: UInt32(from), to: UInt32(to))
        }
        reloadPlaylistsSlice()
        scheduleBackgroundSync()
    }

    public func downloadForVideo(_ videoId: String) -> OfflineDownload? {
        downloads.first { $0.id == videoId }
    }

    @discardableResult
    public func startDownload(source: Source, request: SourceSheetRequest) throws -> OfflineDownload {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let input = StartDownloadInput(
            metaId: request.card.id,
            kind: request.card.kind,
            videoId: request.videoId,
            name: request.card.name,
            poster: request.card.poster,
            background: request.card.background,
            season: request.season,
            episode: request.episode,
            episodeTitle: request.episodeTitle,
            quality: source.label.isEmpty ? source.addon : source.label,
            url: source.url,
            headers: source.headers
        )
        let started = try withBatchedLocalReload(suppressing: [.downloads]) {
            try client.downloadStart(input: input)
        }
        reloadDownloadsSlice()
        return started
    }

    public func pauseDownload(id: String) {
        withBatchedLocalReload(suppressing: [.downloads]) {
            client?.downloadPause(videoId: id)
        }
        reloadDownloadsSlice()
    }

    public func resumeDownload(id: String) {
        withBatchedLocalReload(suppressing: [.downloads]) {
            client?.downloadResume(videoId: id)
        }
        reloadDownloadsSlice()
    }

    public func deleteDownload(id: String) {
        withBatchedLocalReload(suppressing: [.downloads]) {
            _ = client?.downloadDelete(videoId: id)
        }
        reloadDownloadsSlice()
    }

    public func markWatched(resume: Resume) {
        lastError = nil
        guard let client else { return }
        do {
            try withBatchedLocalReload(suppressing: [.progress]) {
                try client.markWatched(resume: resume)
            }
            reloadProgressSlice()
            scheduleBackgroundSync()
        } catch {
            recordLastError(error.localizedDescription)
        }
    }

    public func markUnwatched(videoId: String) {
        lastError = nil
        guard let client else { return }
        do {
            _ = try withBatchedLocalReload(suppressing: [.progress]) {
                try client.markUnwatched(videoId: videoId)
            }
            reloadProgressSlice()
            scheduleBackgroundSync()
        } catch {
            recordLastError(error.localizedDescription)
        }
    }

    /// Batched mark-unwatched across multiple video IDs performing 1 reload and 1 background sync.
    /// Returns prior `Resume` snapshots so callers can offer an Undo toast via `restoreResumes(_:)`.
    @discardableResult
    public func markEpisodesUnwatched(_ videoIds: [String]) -> [Resume] {
        lastError = nil
        guard let client, !videoIds.isEmpty else { return [] }
        let idSet = Set(videoIds)
        var candidateMetaIDs: Set<String> = []
        for id in videoIds {
            if let colon = id.firstIndex(of: ":") {
                candidateMetaIDs.insert(String(id[..<colon]))
            }
            candidateMetaIDs.insert(id)
        }
        for entry in continueWatching where idSet.contains(entry.videoId) {
            candidateMetaIDs.insert(entry.metaId)
        }
        for entry in watchHistory where idSet.contains(entry.videoId) {
            candidateMetaIDs.insert(entry.metaId)
        }

        var priorByVideo: [String: Resume] = [:]
        for metaId in candidateMetaIDs {
            for entry in client.progressFor(metaId: metaId) where idSet.contains(entry.videoId) {
                priorByVideo[entry.videoId] = entry
            }
        }
        let snapshots = videoIds.compactMap { priorByVideo[$0] }

        do {
            try withBatchedLocalReload(suppressing: [.progress]) {
                for id in videoIds {
                    _ = try client.markUnwatched(videoId: id)
                }
            }
        } catch {
            recordLastError(error.localizedDescription)
        }
        reloadProgressSlice()
        scheduleBackgroundSync()
        return snapshots
    }

    /// Batched mark-watched across tuple items performing 1 reload and 1 background sync.
    /// Returns prior `Resume` snapshots (using zero-position sentinels for previously unwatched videos)
    /// so `restoreResumes(_:)` cleanly undoes the entire batch.
    @discardableResult
    public func markEpisodesWatched(
        _ items: [(videoId: String, metaId: String, kind: String, duration: Double)]
    ) -> [Resume] {
        lastError = nil
        guard let client, !items.isEmpty else { return [] }
        let metaIDs = Set(items.map(\.metaId))
        var existingByVideo: [String: Resume] = [:]
        for metaId in metaIDs {
            for entry in client.progressFor(metaId: metaId) {
                existingByVideo[entry.videoId] = entry
            }
        }
        let libraryByID = Dictionary(uniqueKeysWithValues: library.map { ($0.id, $0) })
        let nowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
        var snapshots: [Resume] = []

        do {
            try withBatchedLocalReload(suppressing: [.progress]) {
                for item in items {
                    let prior = existingByVideo[item.videoId]
                    let savedTitle = libraryByID[item.metaId]
                    let parsedSE = Self.parseSeasonEpisode(from: item.videoId)
                    let priorDuration = prior?.duration ?? 0
                    let dur = item.duration > 0 ? item.duration : (priorDuration > 0 ? priorDuration : 3600)
                    if let prior {
                        snapshots.append(prior)
                    } else {
                        snapshots.append(
                            Resume(
                                metaId: item.metaId,
                                videoId: item.videoId,
                                kind: item.kind,
                                name: savedTitle?.name ?? item.metaId,
                                poster: savedTitle?.poster,
                                background: nil,
                                season: parsedSE.season,
                                episode: parsedSE.episode,
                                episodeTitle: nil,
                                position: 0,
                                duration: 0,
                                streamJson: "",
                                updatedAt: 0
                            )
                        )
                    }
                    let resolvedName: String = if let priorName = prior?.name, !priorName.isEmpty {
                        priorName
                    } else {
                        savedTitle?.name ?? item.metaId
                    }
                    let resume = Resume(
                        metaId: item.metaId,
                        videoId: item.videoId,
                        kind: item.kind,
                        name: resolvedName,
                        poster: prior?.poster ?? savedTitle?.poster,
                        background: prior?.background,
                        season: prior?.season ?? parsedSE.season,
                        episode: prior?.episode ?? parsedSE.episode,
                        episodeTitle: prior?.episodeTitle,
                        position: dur,
                        duration: dur,
                        streamJson: prior?.streamJson ?? "",
                        updatedAt: nowMs
                    )
                    try client.markWatched(resume: resume)
                }
            }
        } catch {
            recordLastError(error.localizedDescription)
        }
        reloadProgressSlice()
        scheduleBackgroundSync()
        return snapshots
    }

    /// Rich batched mark-watched overload for `[Episode]` + `Card` (1 reload + 1 background sync)
    /// returning prior `Resume` snapshots for Undo toasts.
    @discardableResult
    public func markEpisodesWatched(
        episodes: [Episode],
        card: Card,
        runtimeSec: Double? = nil
    ) -> [Resume] {
        lastError = nil
        guard let client, !episodes.isEmpty else { return [] }
        let existingByVideo = Dictionary(
            uniqueKeysWithValues: client.progressFor(metaId: card.id).map { ($0.videoId, $0) }
        )
        let defaultDuration: Double = if let runtimeSec, runtimeSec > 0 {
            runtimeSec
        } else {
            3600
        }
        let nowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
        var snapshots: [Resume] = []

        do {
            try withBatchedLocalReload(suppressing: [.progress]) {
                for ep in episodes {
                    let prior = existingByVideo[ep.id]
                    if let prior {
                        snapshots.append(prior)
                    } else {
                        snapshots.append(
                            Resume(
                                metaId: card.id,
                                videoId: ep.id,
                                kind: card.kind,
                                name: card.name,
                                poster: card.poster,
                                background: card.background,
                                season: ep.season,
                                episode: ep.episode,
                                episodeTitle: ep.title,
                                position: 0,
                                duration: 0,
                                streamJson: "",
                                updatedAt: 0
                            )
                        )
                    }
                    let priorDuration = prior?.duration ?? 0
                    let dur = priorDuration > 0 ? priorDuration : defaultDuration
                    let resume = Resume(
                        metaId: card.id,
                        videoId: ep.id,
                        kind: card.kind,
                        name: card.name,
                        poster: card.poster,
                        background: card.background,
                        season: ep.season,
                        episode: ep.episode,
                        episodeTitle: ep.title,
                        position: dur,
                        duration: dur,
                        streamJson: prior?.streamJson ?? "",
                        updatedAt: nowMs
                    )
                    try client.markWatched(resume: resume)
                }
            }
        } catch {
            recordLastError(error.localizedDescription)
        }
        reloadProgressSlice()
        scheduleBackgroundSync()
        return snapshots
    }

    public func markSeasonWatched(episodes: [Episode], card: Card) {
        _ = markEpisodesWatched(episodes: episodes, card: card)
    }

    /// Removes a title from Continue Watching WITHOUT wiping already-completed episodes of a series.
    /// Only unfinished in-progress entries (`progressFraction < PolarWatched.threshold`) are reset,
    /// returning their prior `Resume` snapshots for a 6s Undo toast.
    @discardableResult
    public func removeFromContinueWatching(metaId: String) -> [Resume] {
        lastError = nil
        guard let client else { return [] }
        let entries = client.progressFor(metaId: metaId)
        let unfinished = entries.filter { entry in
            entry.position > 0 && (entry.duration <= 0 || entry.progressFraction < PolarWatched.threshold)
        }
        guard !unfinished.isEmpty else { return [] }
        do {
            try withBatchedLocalReload(suppressing: [.progress]) {
                for entry in unfinished {
                    _ = try client.markUnwatched(videoId: entry.videoId)
                }
            }
        } catch {
            recordLastError(error.localizedDescription)
        }
        reloadProgressSlice()
        scheduleBackgroundSync()
        return unfinished
    }

    /// Removes a single in-progress `videoId` from Continue Watching while preserving every other
    /// episode's watched state, returning its prior `Resume` snapshot for an Undo toast.
    @discardableResult
    public func removeFromContinueWatching(videoId: String, metaId: String) -> [Resume] {
        lastError = nil
        guard let client else { return [] }
        let matching = client.progressFor(metaId: metaId).filter { $0.videoId == videoId }
        let snapshots = matching.isEmpty
            ? continueWatching.filter { $0.videoId == videoId }
            : matching
        do {
            try withBatchedLocalReload(suppressing: [.progress]) {
                _ = try client.markUnwatched(videoId: videoId)
            }
        } catch {
            recordLastError(error.localizedDescription)
        }
        reloadProgressSlice()
        scheduleBackgroundSync()
        return snapshots
    }

    /// Restores previously snapshotted `Resume` records (e.g. from Continue Watching removal or
    /// batched episode Undo toasts). Entries with `position > 0` are re-saved via `saveProgress`;
    /// zero-position sentinel entries (previously unwatched) are marked unwatched.
    public func restoreResumes(_ resumes: [Resume]) {
        lastError = nil
        guard let client, !resumes.isEmpty else { return }
        do {
            try withBatchedLocalReload(suppressing: [.progress]) {
                for entry in resumes {
                    if entry.position > 0 {
                        try client.saveProgress(resume: entry)
                    } else {
                        _ = try client.markUnwatched(videoId: entry.videoId)
                    }
                }
            }
        } catch {
            recordLastError(error.localizedDescription)
        }
        reloadProgressSlice()
        scheduleBackgroundSync()
    }

    private static func parseSeasonEpisode(from videoId: String) -> (season: UInt32?, episode: UInt32?) {
        let parts = videoId.split(separator: ":")
        guard parts.count >= 3,
              let s = UInt32(parts[parts.count - 2]),
              let e = UInt32(parts[parts.count - 1]) else {
            return (nil, nil)
        }
        return (s, e)
    }

    /// Returns the saved resume position (seconds) for a video, or `0` if unwatched/finished.
    public func progressForVideo(metaId: String, videoId: String) -> Double {
        guard let client else { return 0 }
        guard let entry = client.progressFor(metaId: metaId).first(where: { $0.videoId == videoId }) else {
            return 0
        }
        guard entry.duration > 0 else { return max(0, entry.position) }
        let threshold = Double(settings.watchedThreshold) / 100.0
        if entry.position / entry.duration >= threshold {
            return 0
        }
        return max(0, entry.position)
    }

    public func exportLibraryJSON() throws -> String {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        return try client.exportLibraryJson()
    }

    @discardableResult
    public func importLibraryJSON(_ json: String) throws -> LibraryImportSummary {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let summary = try client.importLibraryJson(json: json)
        reloadLocalState()
        scheduleBackgroundSync()
        return summary
    }

    // MARK: - Search History (Profile-Space Scoped)

    private func recentSearchesKey(for space: String) -> String {
        "\(recentKeyPrefix).\(space)"
    }

    private func reloadRecentSearches(for space: String) {
        loadedRecentSearchesSpace = space
        let scopedKey = recentSearchesKey(for: space)
        if let scoped = defaults.stringArray(forKey: scopedKey) {
            if recentSearches != scoped { recentSearches = scoped }
            return
        }
        if space == "local", let legacy = defaults.stringArray(forKey: recentKeyPrefix) {
            defaults.set(legacy, forKey: scopedKey)
            defaults.removeObject(forKey: recentKeyPrefix)
            if recentSearches != legacy { recentSearches = legacy }
            return
        }
        if !recentSearches.isEmpty { recentSearches = [] }
    }

    public func recordSearch(_ query: String) {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        var next = recentSearches.filter { $0.caseInsensitiveCompare(trimmed) != .orderedSame }
        next.insert(trimmed, at: 0)
        if next.count > 10 {
            next = Array(next.prefix(10))
        }
        recentSearches = next
        defaults.set(next, forKey: recentSearchesKey(for: accountStatus.activeSpace))
    }

    public func removeRecentSearch(_ query: String) {
        recentSearches.removeAll { $0 == query }
        defaults.set(recentSearches, forKey: recentSearchesKey(for: accountStatus.activeSpace))
    }

    public func clearRecentSearches() {
        recentSearches = []
        defaults.removeObject(forKey: recentSearchesKey(for: accountStatus.activeSpace))
        if accountStatus.activeSpace == "local" {
            defaults.removeObject(forKey: recentKeyPrefix)
        }
    }

    // MARK: - Deep Links

    /// Validates a deep-linked add-on manifest URL: strictly `https://`, public routable host
    /// (rejects localhost, local/internal/metadata names, and private/loopback/link-local/ULA IPs),
    /// no embedded credentials or fragment, and path ending with `/manifest.json`.
    public static func validatedDeepLinkAddonURL(_ raw: String) -> String? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              trimmed.rangeOfCharacter(from: .controlCharacters) == nil,
              let comps = URLComponents(string: trimmed),
              comps.scheme?.lowercased() == "https",
              comps.user == nil,
              comps.password == nil,
              comps.fragment == nil,
              let host = comps.host,
              !host.isEmpty
        else {
            return nil
        }
        // Reject raw `@` in authority even if URLComponents accepted an unusual encoding.
        if let schemeEnd = trimmed.range(of: "://") {
            let afterScheme = trimmed[schemeEnd.upperBound...]
            let authority = afterScheme.split(separator: "/", maxSplits: 1).first ?? ""
            if authority.contains("@") {
                return nil
            }
        }
        if let port = comps.port, !(1...65535).contains(port) {
            return nil
        }
        let path = comps.path
        let encodedPath = comps.percentEncodedPath
        guard path.hasSuffix("/manifest.json"),
              !path.split(separator: "/").contains(".."),
              !encodedPath.lowercased().contains("%2e%2e")
        else {
            return nil
        }
        guard !CoreDiagnostics.isNonPublicHost(host) else {
            return nil
        }
        return comps.url?.absoluteString
    }

    private static func queryValue(in comps: URLComponents?, names: [String]) -> String? {
        guard let items = comps?.queryItems else { return nil }
        let lowered = Set(names.map { $0.lowercased() })
        return items.first(where: { lowered.contains($0.name.lowercased()) })?.value
    }

    private static let allowedUniversalLinkHosts: Set<String> = [
        "getpolar.app",
        "www.getpolar.app",
    ]

    /// Handles `stremio://`, `polarity://`, `getpolar.app` Universal Links, and `file://` local
    /// video URLs safely (add-on links are strictly validated and always require explicit confirmation).
    public func handleDeepLink(_ url: URL) {
        lastDeepLink = url
        guard let scheme = url.scheme?.lowercased() else { return }
        if scheme == "file" {
            if let imported = localFiles.importURL(url) {
                pendingLocalFilePlayback = imported
            } else if let err = localFiles.lastImportError {
                recordLastError(err)
            }
            return
        }
        if scheme == "stremio" {
            let raw = url.absoluteString
            guard let prefixRange = raw.range(of: "stremio://", options: [.anchored, .caseInsensitive]) else {
                recordLastError("That add-on link isn't valid.")
                return
            }
            let rest = String(raw[prefixRange.upperBound...])
            guard !rest.isEmpty, !rest.hasPrefix("/") else {
                recordLastError("That add-on link isn't valid.")
                return
            }
            let converted = "https://\(rest)"
            guard let validated = Self.validatedDeepLinkAddonURL(converted) else {
                recordLastError("Add-on links must use a public https:// manifest.json address.")
                return
            }
            pendingAddonURL = validated
            showingSettings = true
        } else if scheme == "polarity" {
            let comps = URLComponents(url: url, resolvingAgainstBaseURL: false)
            let host = url.host?.lowercased()
            if host == "oauth" {
                pendingOAuthCallbackURL = url
                _ = OAuthSessionRunner.shared.handleExternalCallback(url)
            } else if host == "addon" {
                if let manifestURL = Self.queryValue(in: comps, names: ["url"]),
                   let validated = Self.validatedDeepLinkAddonURL(manifestURL) {
                    pendingAddonURL = validated
                    showingSettings = true
                } else {
                    recordLastError("Add-on links must use a public https:// manifest.json address.")
                }
            } else if host == "tv" || host == "tv-sign-in" || host == "sign-in" {
                let rawCode = Self.queryValue(in: comps, names: ["code"])
                    ?? url.pathComponents.last(where: { $0 != "/" })
                    ?? ""
                if isValidTvSignInCode(typed: rawCode) {
                    pendingTvCode = formatTvSignInCode(typed: rawCode)
                    showingSettings = true
                }
            } else if host == "friend" || host == "friends" {
                let rawCode = Self.queryValue(in: comps, names: ["code"])
                    ?? url.pathComponents.last(where: { $0 != "/" })
                    ?? ""
                let normalized = normalizeFriendCode(input: rawCode)
                if normalized.count == 8 {
                    pendingFriendCode = formatFriendCode(input: normalized)
                }
                pendingSettingsRoute = "friends"
                showingSettings = true
            } else if host == "title" || host == "detail" {
                let parts = url.pathComponents.filter { $0 != "/" }
                if parts.count >= 2 {
                    let kind = parts[0].lowercased()
                    let id = parts[1]
                    if (kind == "movie" || kind == "series"), !id.isEmpty {
                        applyNotificationRoute(.detail(kind: kind, id: id))
                    }
                }
            } else if host == "party" {
                let raw = Self.queryValue(in: comps, names: ["code", "t"])
                    ?? url.pathComponents.last(where: { $0 != "/" })
                    ?? ""
                let code = normalizePartyCode(input: raw)
                if code.count == 6 {
                    pendingPartyCode = code
                    showingWatchParty = true
                }
            } else if host == "settings" {
                showingSettings = true
            } else if host == "home" {
                suppressNextTabDrawerClose = false
                selectedTab = .home
            } else if host == "discover" {
                suppressNextTabDrawerClose = false
                selectedTab = .discover
            } else if host == "anime" {
                suppressNextTabDrawerClose = false
                selectedTab = .anime
            } else if host == "library" {
                suppressNextTabDrawerClose = false
                selectedTab = .library
            } else if host == "search" {
                suppressNextTabDrawerClose = false
                selectedTab = .search
            }
        } else if scheme == "https" || scheme == "http" {
            guard let host = url.host?.lowercased(), Self.allowedUniversalLinkHosts.contains(host) else {
                return
            }
            let comps = URLComponents(url: url, resolvingAgainstBaseURL: false)
            let parts = url.pathComponents.filter { $0 != "/" }
            if parts.first?.lowercased() == "party" {
                let raw = parts.count >= 2
                    ? parts[1]
                    : (Self.queryValue(in: comps, names: ["t", "code"]) ?? "")
                let code = normalizePartyCode(input: raw)
                if code.count == 6 {
                    pendingPartyCode = code
                    showingWatchParty = true
                }
            } else if parts.first?.lowercased() == "friend" || parts.first?.lowercased() == "friends" {
                let raw = parts.count >= 2
                    ? parts[1]
                    : (Self.queryValue(in: comps, names: ["code"]) ?? "")
                let normalized = normalizeFriendCode(input: raw)
                if normalized.count == 8 {
                    pendingFriendCode = formatFriendCode(input: normalized)
                }
                pendingSettingsRoute = "friends"
                showingSettings = true
            } else if parts.first?.lowercased() == "watch",
                      let kind = Self.queryValue(in: comps, names: ["type"])?.lowercased(),
                      let id = Self.queryValue(in: comps, names: ["id"]),
                      (kind == "movie" || kind == "series"),
                      !id.isEmpty {
                applyNotificationRoute(.detail(kind: kind, id: id))
            }
        }
    }

    public func currentDeviceCapabilities() -> DeviceCapabilities {
        let idiom = UIDevice.current.userInterfaceIdiom
        let form: DeviceFormFactor
        switch idiom {
        case .tv: form = .tv
        case .pad: form = .tablet
        default: form = .phone
        }
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let activeScreen = scenes.first(where: { $0.activationState == .foregroundActive })?.screen
            ?? scenes.first(where: { $0.activationState == .foregroundInactive })?.screen
            ?? scenes.first?.screen
        #if os(tvOS)
        let fallbackBounds = CGRect(x: 0, y: 0, width: 3840, height: 2160)
        #else
        let fallbackBounds = CGRect(x: 0, y: 0, width: 1179, height: 2556)
        #endif
        let nativeBounds = activeScreen?.nativeBounds ?? fallbackBounds
        let shortSide = min(nativeBounds.width, nativeBounds.height)
        let screenHeight = UInt16(min(max(Int(shortSide.rounded()), 720), 4320))
        let hevcSupported = VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC)
        let av1Supported = VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1)
        let hdrEligible = AVPlayer.eligibleForHDRPlayback
        #if os(iOS)
        let screenSupportsEDR = (activeScreen?.potentialEDRHeadroom ?? 1.0) > 1.0
        let hdrSupported = screenSupportsEDR && hdrEligible
        let dvSupported = hdrSupported && hevcSupported
        #else
        let hdrSupported = hdrEligible
        let dvSupported = hdrSupported && hevcSupported
        #endif
        return DeviceCapabilities(
            screen: screenHeight,
            preferScreen: settings.preferScreenResolution,
            hdr: hdrSupported,
            dolbyVision: dvSupported,
            hevc: hevcSupported,
            av1: av1Supported,
            form: form
        )
    }

    fileprivate func handleClientEvents(_ events: Set<AppClientEventKind>) {
        if events.contains(.account) {
            reloadLocalState()
            return
        }
        if events.contains(.progress) {
            reloadProgressSlice()
            if !isSyncing && Date().timeIntervalSince(lastSyncFinishedAt) > 1.5 {
                scheduleBackgroundSync()
            }
        }
        if events.contains(.downloads) {
            reloadDownloadsSlice()
        }
        if events.contains(.library) {
            reloadLibrarySlice()
        }
        if events.contains(.playlists) {
            reloadPlaylistsSlice()
        }
        if events.contains(.addons) {
            reloadAddonsSlice()
        }
        if events.contains(.settings) {
            reloadSettingsSlice()
        }
        if events.contains(.trackers) {
            reloadTrackersSlice()
        }
        if events.contains(.party) {
            watchParty.refreshState()
        }
    }
}
