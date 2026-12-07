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

    func asPlaybackRequest(resumeAt: Double = 0) -> PlaybackSessionRequest {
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
            resumeAt: resumeAt
        )
    }
}

public extension LocalMediaFile {
    func asPlaybackRequest(resolvedURL: URL) -> PlaybackSessionRequest {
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
            resumeAt: 0
        )
    }
}

private final class AppEventBridge: ClientEventSink, @unchecked Sendable {
    private let lock = NSLock()
    private weak var target: AppModel?

    func attach(_ model: AppModel) {
        lock.lock()
        target = model
        lock.unlock()
    }

    func onEvent(event: ClientEvent) {
        lock.lock()
        let model = target
        lock.unlock()
        guard let model else { return }
        Task { @MainActor in
            model.handleClientEvent(event)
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
    public private(set) var downloads: [OfflineDownload] = []
    public private(set) var downloadsStorage: DownloadsStorageSummary?
    public let localFiles: LocalFilesManager
    public let watchParty: WatchPartySession
    public let notifications: NotificationsManager
    public private(set) var trackers: [TrackerStatusInfo] = []
    public private(set) var settings: PolarSettingsDocument = PolarSettingsDocument() {
        didSet {
            PolarColors.applyAccent(settings.accentColor)
            PolarFont.applyFontPreference(settings.uiFont)
            PolarWatched.threshold = Double(settings.watchedThreshold) / 100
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

    private let defaults: UserDefaults
    private let recentKey = "polarity.recentSearches.v1"
    private var scheduledSyncTask: Task<Void, Never>?
    private var activeSyncTask: Task<Void, Never>?
    private var syncGeneration: UInt64 = 0
    private var needsResync = false
    private var isSigningOut = false
    private var lastSyncFinishedAt: Date = .distantPast
    private var lastDownloadStates: [String: OfflineDownloadState] = [:]

    public var activeProfile: AccountProfile? {
        guard let id = accountStatus.activeProfileId else { return nil }
        return accountStatus.profiles.first { $0.id == id }
    }

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.localFiles = LocalFilesManager(defaults: defaults)
        self.watchParty = WatchPartySession()
        self.notifications = NotificationsManager(defaults: defaults)
        self.recentSearches = defaults.stringArray(forKey: recentKey) ?? []

        do {
            let paths = try PolarClient.defaultPaths()
            let sink = AppEventBridge()
            let createdClient = try PolarClient(paths: paths, secrets: KeychainSecretStore(), events: sink)
            self.client = createdClient
            self.startError = nil
            sink.attach(self)
            watchParty.bind(client: createdClient)
            configureAccountFromBundle(createdClient)
            wireNotificationRouting()
            reloadLocalState()
            if accountStatus.signedIn && accountStatus.configured {
                Task { [weak self] in
                    await self?.syncNow()
                }
            }
        } catch {
            self.client = nil
            self.startError = error.localizedDescription
        }
    }

    /// Designated initializer for tests and previews with an explicit `PolarClient`.
    public init(client: PolarClient, defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.localFiles = LocalFilesManager(defaults: defaults)
        self.watchParty = WatchPartySession(client: client)
        self.notifications = NotificationsManager(defaults: defaults)
        self.recentSearches = defaults.stringArray(forKey: recentKey) ?? []
        self.client = client
        self.startError = nil
        wireNotificationRouting()
        reloadLocalState()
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

    public func reloadLocalState() {
        guard let client else { return }
        indexSource = client.indexSource()
        secretsPlace = client.secretsPlace()
        shelves = client.homeShelves()
        library = client.library()
        libraryIDs = Set(library.map(\.id))
        continueWatching = client.continueWatching()
        watchHistory = client.watchHistory()
        playlists = client.playlists()
        let nextDownloads = client.downloads()
        detectFinishedDownloads(previous: lastDownloadStates, current: nextDownloads, client: client)
        lastDownloadStates = Dictionary(uniqueKeysWithValues: nextDownloads.map { ($0.id, $0.state) })
        downloads = nextDownloads
        downloadsStorage = client.downloadsStorage()
        addons = client.addons()
        addonCatalogs = client.addonCatalogs()
        accountStatus = client.accountStatus()
        trackers = client.trackersStatus()
        secretsStatus = client.secretsStatus()
        if let json = try? client.settingsJson() {
            settings = PolarSettingsDocument.from(jsonString: json)
        }
        applyStartPageOnce()
        watchParty.refreshState()
    }

    /// Persists typed Settings back into Rust `polarity.json` (routing API keys to Keychain)
    /// and schedules background account sync when signed in.
    public func saveSettings(
        _ next: PolarSettingsDocument,
        secretOverrides: [String: String?] = [:]
    ) {
        settings = next
        guard let client else { return }
        do {
            let existing = (try? client.settingsJson()) ?? "{}"
            let merged = try next.mergedJSON(into: existing, secretOverrides: secretOverrides)
            try client.updateSettingsJson(json: merged)
            try? client.flush()
            reloadLocalState()
            scheduleBackgroundSync()
        } catch {
            lastError = error.localizedDescription
        }
    }

    /// Removes a single API key (`tmdbKey`, `mdblistKey`, `omdbKey`, `seekrKey`) from Settings and Keychain.
    public func clearSecretKey(_ key: String) {
        saveSettings(settings, secretOverrides: [key: nil])
    }

    /// Resets all preferences back to Polarity defaults, optionally keeping Keychain API keys.
    public func resetSettings(keepSecrets: Bool = true) {
        guard let client else { return }
        do {
            try client.resetSettings(keepSecrets: keepSecrets)
            try? client.flush()
            reloadLocalState()
            scheduleBackgroundSync()
        } catch {
            lastError = error.localizedDescription
        }
    }

    public func setAddonDisabled(manifestUrl: String, disabled: Bool) {
        guard let client else { return }
        do {
            _ = try client.addonSetDisabled(manifestUrl: manifestUrl, disabled: disabled)
            reloadLocalState()
            scheduleBackgroundSync()
        } catch {
            lastError = error.localizedDescription
        }
    }

    public func removeAddon(manifestUrl: String) {
        guard let client else { return }
        do {
            _ = try client.addonRemove(manifestUrl: manifestUrl)
            reloadLocalState()
            scheduleBackgroundSync()
        } catch {
            lastError = error.localizedDescription
        }
    }

    public func moveAddon(from: Int, to: Int) {
        guard let client, from >= 0, to >= 0 else { return }
        do {
            _ = try client.addonMove(from: UInt32(from), to: UInt32(to))
            reloadLocalState()
            scheduleBackgroundSync()
        } catch {
            lastError = error.localizedDescription
        }
    }

    @discardableResult
    public func refreshAddon(manifestUrl: String) async throws -> InstalledAddonInfo {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let refreshed = try await client.addonRefresh(manifestUrl: manifestUrl)
        reloadLocalState()
        scheduleBackgroundSync()
        return refreshed
    }

    public func cacheSizeBytes() -> UInt64 {
        client?.cacheSizeBytes() ?? 0
    }

    @discardableResult
    public func clearAllCaches() async -> UInt64 {
        await ImagePipeline.shared.clearMemoryCache()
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
            let confirmed = try client.toggleLibrary(item: card.asSavedTitle)
            if confirmed != nextSaved {
                reloadLocalState()
            }
            scheduleBackgroundSync()
            return confirmed
        } catch {
            lastError = error.localizedDescription
            reloadLocalState()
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
        do {
            _ = try await client.accountRefreshProfiles()
            reloadLocalState()
        } catch {
            accountError = error.localizedDescription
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
        accountStatus = try await client.accountDeleteProfile(profileId: id)
        if previousActive == id || accountStatus.activeProfileId != previousActive {
            syncGeneration &+= 1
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
            guard let pin, await client.accountVerifyProfilePinAsync(profileId: id, pin: pin) else {
                throw CoreError.Unsupported(message: "Incorrect profile PIN.")
            }
        }
        scheduledSyncTask?.cancel()
        scheduledSyncTask = nil
        syncGeneration &+= 1
        accountStatus = try await client.accountSelectProfile(profileId: id, importLocal: importLocal)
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
                    self.accountError = error.localizedDescription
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
        scheduledSyncTask?.cancel()
        scheduledSyncTask = nil
        syncGeneration &+= 1
        needsResync = false
        guard let client else { return }
        isSigningOut = true
        defer { isSigningOut = false }
        do {
            accountStatus = try await client.accountSignOut(flushFirst: flushFirst)
            syncGeneration &+= 1
            needsResync = false
            lastSyncSummary = nil
            accountError = nil
            reloadLocalState()
        } catch {
            accountError = error.localizedDescription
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

    @discardableResult
    public func createPlaylist(name: String, firstCard: Card? = nil) throws -> PlaylistRecord {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let entry = firstCard.map { PlaylistEntry(id: $0.id, kind: $0.kind, name: $0.name, poster: $0.poster) }
        let created = try client.playlistCreate(name: name, first: entry)
        reloadLocalState()
        scheduleBackgroundSync()
        return created
    }

    public func renamePlaylist(id: String, name: String) throws {
        guard let client else { return }
        _ = try client.playlistRename(id: id, name: name)
        reloadLocalState()
        scheduleBackgroundSync()
    }

    public func deletePlaylist(id: String) throws {
        guard let client else { return }
        _ = try client.playlistDelete(id: id)
        reloadLocalState()
        scheduleBackgroundSync()
    }

    public func togglePlaylistMembership(playlistId: String, card: Card) throws {
        guard let client else { return }
        let exists = playlists.first(where: { $0.id == playlistId })?.items.contains(where: { $0.id == card.id }) ?? false
        if exists {
            _ = try client.playlistRemoveItem(id: playlistId, itemId: card.id)
        } else {
            _ = try client.playlistAddItem(
                id: playlistId,
                item: PlaylistEntry(id: card.id, kind: card.kind, name: card.name, poster: card.poster)
            )
        }
        reloadLocalState()
        scheduleBackgroundSync()
    }

    public func movePlaylistItem(playlistId: String, from: Int, to: Int) throws {
        guard let client, from >= 0, to >= 0 else { return }
        _ = try client.playlistMoveItem(id: playlistId, from: UInt32(from), to: UInt32(to))
        reloadLocalState()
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
        let started = try client.downloadStart(input: input)
        reloadLocalState()
        return started
    }

    public func pauseDownload(id: String) {
        client?.downloadPause(videoId: id)
        reloadLocalState()
    }

    public func resumeDownload(id: String) {
        client?.downloadResume(videoId: id)
        reloadLocalState()
    }

    public func deleteDownload(id: String) {
        _ = client?.downloadDelete(videoId: id)
        reloadLocalState()
    }

    public func markWatched(resume: Resume) {
        try? client?.markWatched(resume: resume)
        reloadLocalState()
        scheduleBackgroundSync()
    }

    public func markUnwatched(videoId: String) {
        _ = try? client?.markUnwatched(videoId: videoId)
        reloadLocalState()
        scheduleBackgroundSync()
    }

    public func markSeasonWatched(episodes: [Episode], card: Card) {
        guard let client, !episodes.isEmpty else { return }
        for ep in episodes {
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
                position: 3600,
                duration: 3600,
                streamJson: "",
                updatedAt: 0
            )
            try? client.markWatched(resume: resume)
        }
        reloadLocalState()
        scheduleBackgroundSync()
    }

    public func removeFromContinueWatching(metaId: String) {
        _ = try? client?.removeFromContinueWatching(metaId: metaId)
        reloadLocalState()
        scheduleBackgroundSync()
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

    // MARK: - Search History

    public func recordSearch(_ query: String) {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        var next = recentSearches.filter { $0.caseInsensitiveCompare(trimmed) != .orderedSame }
        next.insert(trimmed, at: 0)
        if next.count > 10 {
            next = Array(next.prefix(10))
        }
        recentSearches = next
        defaults.set(next, forKey: recentKey)
    }

    public func removeRecentSearch(_ query: String) {
        recentSearches.removeAll { $0 == query }
        defaults.set(recentSearches, forKey: recentKey)
    }

    public func clearRecentSearches() {
        recentSearches = []
        defaults.removeObject(forKey: recentKey)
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

    /// Handles `stremio://` and `polarity://` deep links safely (add-on links are strictly validated
    /// and always require explicit confirmation).
    public func handleDeepLink(_ url: URL) {
        lastDeepLink = url
        guard let scheme = url.scheme?.lowercased() else { return }
        if scheme == "stremio" {
            let raw = url.absoluteString
            guard let prefixRange = raw.range(of: "stremio://", options: [.anchored, .caseInsensitive]) else {
                return
            }
            let rest = String(raw[prefixRange.upperBound...])
            guard !rest.isEmpty, !rest.hasPrefix("/") else { return }
            let converted = "https://\(rest)"
            guard let validated = Self.validatedDeepLinkAddonURL(converted) else { return }
            pendingAddonURL = validated
            showingSettings = true
        } else if scheme == "polarity" {
            let comps = URLComponents(url: url, resolvingAgainstBaseURL: false)
            let host = url.host?.lowercased()
            if host == "addon",
               let manifestURL = comps?.queryItems?.first(where: { $0.name == "url" })?.value,
               let validated = Self.validatedDeepLinkAddonURL(manifestURL) {
                pendingAddonURL = validated
                showingSettings = true
            } else if host == "tv" || host == "tv-sign-in" || host == "sign-in" {
                let rawCode = comps?.queryItems?.first(where: { $0.name == "code" })?.value
                    ?? url.pathComponents.last(where: { $0 != "/" })
                    ?? ""
                if isValidTvSignInCode(typed: rawCode) {
                    pendingTvCode = formatTvSignInCode(typed: rawCode)
                    showingSettings = true
                }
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
                let raw = comps?.queryItems?.first(where: { $0.name == "code" || $0.name == "t" })?.value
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
            let comps = URLComponents(url: url, resolvingAgainstBaseURL: false)
            let parts = url.pathComponents.filter { $0 != "/" }
            if parts.first?.lowercased() == "party" {
                let raw = parts.count >= 2
                    ? parts[1]
                    : (comps?.queryItems?.first(where: { $0.name == "t" || $0.name == "code" })?.value ?? "")
                let code = normalizePartyCode(input: raw)
                if code.count == 6 {
                    pendingPartyCode = code
                    showingWatchParty = true
                }
            } else if parts.first?.lowercased() == "watch",
                      let kind = comps?.queryItems?.first(where: { $0.name == "type" })?.value?.lowercased(),
                      let id = comps?.queryItems?.first(where: { $0.name == "id" })?.value,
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
        let activeScreen = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first?.screen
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
        return DeviceCapabilities(
            screen: screenHeight,
            preferScreen: settings.preferScreenResolution,
            hdr: true,
            dolbyVision: true,
            hevc: hevcSupported,
            av1: av1Supported,
            form: form
        )
    }

    fileprivate func handleClientEvent(_ event: ClientEvent) {
        switch event {
        case .progressChanged:
            reloadLocalState()
            if !isSyncing && Date().timeIntervalSince(lastSyncFinishedAt) > 1.5 {
                scheduleBackgroundSync()
            }
        case .libraryChanged, .addonsChanged, .settingsChanged, .accountChanged, .playlistsChanged, .downloadsChanged, .trackersChanged:
            reloadLocalState()
        case .partyChanged:
            watchParty.refreshState()
        case .probe:
            break
        }
    }
}
